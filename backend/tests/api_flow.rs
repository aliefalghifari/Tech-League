mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tech_league_backend::api::{AppState, Server};
use tech_league_backend::auth::JwtService;
use tech_league_backend::db;

fn start_server(database_url: &str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind port test");
    let addr = listener.local_addr().expect("alamat listener");
    let jwt = JwtService::ephemeral(3600).expect("JWT test");
    Server::with_state(listener, AppState::new(database_url, jwt)).spawn();
    addr
}

fn call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let body_text = body.map(|value| value.to_string());
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(token) = token {
        raw.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(body_text) = &body_text {
        raw.push_str("Content-Type: application/json\r\n");
        raw.push_str(&format!("Content-Length: {}\r\n", body_text.len()));
    }
    raw.push_str("\r\n");

    let mut stream = TcpStream::connect(addr).expect("koneksi ke server test");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("set timeout");
    stream.write_all(raw.as_bytes()).expect("kirim header");
    if let Some(body_text) = &body_text {
        stream.write_all(body_text.as_bytes()).expect("kirim body");
    }
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("baca response");
    let text = String::from_utf8(response).expect("response UTF-8");
    let (head, body) = text.split_once("\r\n\r\n").expect("response terpisah");
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|value| value.parse().ok())
        .expect("status numerik");
    let parsed = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).unwrap_or_else(|_| json!({ "_raw": body }))
    };
    (status, parsed)
}

fn expect_status(response: (u16, Value), expected: u16, label: &str) -> Value {
    let (status, body) = response;
    assert_eq!(status, expected, "{label}: body={body}");
    body
}

/// Alur end-to-end seluruh kelompok endpoint; hanya jalan bila `TEST_DATABASE_URL` di-set.
#[test]
fn full_api_flow_with_database() {
    let Some(database_url) = common::optional_test_database_url("api_flow") else {
        return;
    };
    let addr = start_server(&database_url);
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("waktu sistem")
        .as_nanos()
        % 1_000_000_000;

    let health = expect_status(
        call(addr, "GET", "/api/v1/health", None, None),
        200,
        "health",
    );
    assert_eq!(health, json!({ "status": "ok" }));

    let categories = expect_status(
        call(addr, "GET", "/api/v1/store-categories", None, None),
        200,
        "categories",
    );
    assert_eq!(categories["data"].as_array().map(Vec::len), Some(6));

    let email = format!("flow{unique}@toko.id");
    let registered = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/auth/register",
            None,
            Some(json!({
                "fullName": "Mey",
                "storeName": "Toko Flow",
                "storeCategoryCode": "fashion",
                "email": email,
                "password": "rahasia123",
            })),
        ),
        201,
        "register",
    );
    let token = registered["token"]
        .as_str()
        .expect("token register")
        .to_owned();
    let user_id = registered["user"]["id"]
        .as_str()
        .expect("user id")
        .to_owned();
    assert_eq!(registered["store"]["categoryName"], "Fashion");
    let store_id = registered["store"]["id"]
        .as_str()
        .expect("store id register")
        .to_owned();
    let payment_account_id = {
        let mut client = db::connect(&database_url).expect("koneksi DB test api_flow");
        let row = client
            .query_one(
                "INSERT INTO financial_accounts (store_id, name, account_type)
                 VALUES ($1::text::uuid, 'Kas Flow', 'cash')
                 RETURNING id::text",
                &[&store_id],
            )
            .expect("seed akun pembayaran legacy api_flow");
        row.get::<_, String>(0)
    };

    let logged_in = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "identifier": email, "password": "rahasia123" })),
        ),
        200,
        "login",
    );
    let second_token = logged_in["token"].as_str().expect("token login").to_owned();
    expect_status(
        call(
            addr,
            "POST",
            "/api/v1/auth/logout",
            Some(&second_token),
            None,
        ),
        204,
        "logout second session",
    );
    expect_status(
        call(addr, "GET", "/api/v1/auth/me", Some(&second_token), None),
        401,
        "revoked token",
    );
    let me = expect_status(
        call(addr, "GET", "/api/v1/auth/me", Some(&token), None),
        200,
        "me",
    );
    assert_eq!(me["user"]["email"], email);

    let product = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/products",
            Some(&token),
            Some(json!({
                "sku": format!("TSK{unique}"),
                "name": "Tas Kanvas",
                "price": 149000,
                "reorderLevel": 2,
            })),
        ),
        201,
        "create product",
    );
    let product_id = product["id"].as_str().expect("product id").to_owned();
    let products = expect_status(
        call(
            addr,
            "GET",
            "/api/v1/products?search=kanvas",
            Some(&token),
            None,
        ),
        200,
        "list products",
    );
    assert_eq!(products["meta"]["total"], 1);
    expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/products/{product_id}"),
            Some(&token),
            Some(json!({ "description": "Tebal", "price": 150000 })),
        ),
        200,
        "patch product",
    );
    assert_eq!(
        expect_status(
            call(
                addr,
                "GET",
                &format!("/api/v1/products/{product_id}"),
                Some(&token),
                None,
            ),
            200,
            "product detail",
        )["price"],
        150000
    );

    let movement = expect_status(
        call(
            addr,
            "POST",
            &format!("/api/v1/inventory/{product_id}/movements"),
            Some(&token),
            Some(json!({ "delta": 10, "reason": "inbound" })),
        ),
        201,
        "stock in",
    );
    assert_eq!(movement["quantity"], 10);
    let inventory = expect_status(
        call(addr, "GET", "/api/v1/inventory", Some(&token), None),
        200,
        "inventory list",
    );
    assert_eq!(inventory["data"][0]["quantity"], 10);
    let movements = expect_status(
        call(
            addr,
            "GET",
            &format!("/api/v1/inventory/{product_id}/movements"),
            Some(&token),
            None,
        ),
        200,
        "movement list",
    );
    assert_eq!(movements["meta"]["total"], 1);

    let order = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/orders",
            Some(&token),
            Some(json!({
                "customerName": "Budi",
                "paymentAccountId": payment_account_id,
                "items": [{ "productId": product_id, "quantity": 2 }],
            })),
        ),
        201,
        "create order",
    );
    let order_id = order["id"].as_str().expect("order id").to_owned();
    assert_eq!(order["orderNumber"], "INV-1");
    assert_eq!(order["totalAmount"], 300000);
    let orders = expect_status(
        call(
            addr,
            "GET",
            "/api/v1/orders?status=pending",
            Some(&token),
            None,
        ),
        200,
        "order list",
    );
    assert_eq!(orders["meta"]["total"], 1);
    expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/orders/{order_id}"),
            Some(&token),
            Some(json!({ "paymentStatus": "paid", "status": "waiting_qc" })),
        ),
        200,
        "pay + waiting qc",
    );
    expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/orders/{order_id}"),
            Some(&token),
            Some(json!({ "status": "processing" })),
        ),
        200,
        "processing",
    );
    let shipped = expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/orders/{order_id}"),
            Some(&token),
            Some(json!({ "status": "shipped" })),
        ),
        200,
        "shipped",
    );
    assert_eq!(shipped["status"], "shipped");
    let order_detail = expect_status(
        call(
            addr,
            "GET",
            &format!("/api/v1/orders/{order_id}"),
            Some(&token),
            None,
        ),
        200,
        "order detail",
    );
    let order_item_id = order_detail["items"][0]["id"]
        .as_str()
        .expect("order item id")
        .to_owned();

    let sop = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/qc-sops",
            Some(&token),
            Some(json!({
                "title": "QC Standar",
                "items": [
                    { "instruction": "Periksa jahitan" },
                    { "instruction": "Periksa resleting" },
                ],
            })),
        ),
        201,
        "create sop",
    );
    let sop_id = sop["id"].as_str().expect("sop id").to_owned();
    assert_eq!(
        expect_status(
            call(addr, "GET", "/api/v1/qc-sops", Some(&token), None),
            200,
            "sop list",
        )["meta"]["total"],
        1
    );
    expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/qc-sops/{sop_id}"),
            Some(&token),
            Some(json!({ "items": [{ "instruction": "Periksa jahitan" }] })),
        ),
        200,
        "patch sop",
    );
    assert_eq!(
        expect_status(
            call(
                addr,
                "GET",
                &format!("/api/v1/qc-sops/{sop_id}"),
                Some(&token),
                None,
            ),
            200,
            "sop detail",
        )["items"][0]["position"],
        1
    );

    let inspection = expect_status(
        call(
            addr,
            "POST",
            "/api/v1/qc-inspections",
            Some(&token),
            Some(json!({
                "productId": product_id,
                "sopId": sop_id,
                "orderId": order_id,
                "orderItemId": order_item_id,
            })),
        ),
        201,
        "create inspection",
    );
    let inspection_id = inspection["id"].as_str().expect("inspection id").to_owned();
    let check_id = inspection["checks"][0]["id"]
        .as_str()
        .expect("check id")
        .to_owned();
    let failed = expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/qc-inspections/{inspection_id}"),
            Some(&token),
            Some(json!({
                "checks": [{ "id": check_id, "passed": false, "note": "Jahitan lepas" }],
                "notes": "Gagal",
            })),
        ),
        200,
        "fail inspection",
    );
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["inspectedBy"], user_id);
    let reinspection = expect_status(
        call(
            addr,
            "POST",
            &format!("/api/v1/qc-inspections/{inspection_id}/reinspect"),
            Some(&token),
            None,
        ),
        201,
        "reinspect",
    );
    assert_eq!(reinspection["previousInspectionId"], inspection_id);
    let reinspection_id = reinspection["id"]
        .as_str()
        .expect("reinspection id")
        .to_owned();
    let reinspection_check_id = reinspection["checks"][0]["id"]
        .as_str()
        .expect("reinspection check id")
        .to_owned();
    let passed = expect_status(
        call(
            addr,
            "PATCH",
            &format!("/api/v1/qc-inspections/{reinspection_id}"),
            Some(&token),
            Some(json!({
                "checks": [{ "id": reinspection_check_id, "passed": true }],
            })),
        ),
        200,
        "pass reinspection",
    );
    assert_eq!(passed["status"], "passed");
    assert_eq!(
        expect_status(
            call(
                addr,
                "GET",
                &format!("/api/v1/qc-inspections/{inspection_id}"),
                Some(&token),
                None,
            ),
            200,
            "inspection detail",
        )["status"],
        "failed"
    );
    let inspections = expect_status(
        call(
            addr,
            "GET",
            "/api/v1/qc-inspections?status=failed",
            Some(&token),
            None,
        ),
        200,
        "inspection list",
    );
    assert_eq!(inspections["meta"]["total"], 1);

    let dashboard = expect_status(
        call(addr, "GET", "/api/v1/dashboard", Some(&token), None),
        200,
        "dashboard",
    );
    assert_eq!(dashboard["stats"]["totalProducts"], 1);
    assert_eq!(dashboard["stats"]["totalStock"], 8);
    assert_eq!(dashboard["stats"]["activeOrders"], 1);
    assert_eq!(dashboard["stats"]["revenueToday"], 300000);

    expect_status(
        call(addr, "POST", "/api/v1/auth/logout", Some(&token), None),
        204,
        "logout",
    );
    expect_status(
        call(addr, "GET", "/api/v1/auth/me", Some(&token), None),
        401,
        "token after logout",
    );
}
