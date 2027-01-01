//! Integration test AXUM-10 melalui router Axum aktif dan PostgreSQL nyata:
//! pembuatan toko + provisioning finansial, otorisasi/tenant isolation order,
//! efek FIN-02 melalui HTTP, rollback/idempotency, dan race pencabutan
//! membership.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0010`.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tech_league_backend::api::AppState;
use tech_league_backend::api::router::build_router;
use tech_league_backend::config::Config;
use tech_league_backend::db::sqlx_pool::{SqlxPool, SqlxPoolConfig};

const JWT_SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "kata-sandi-kuat-10";

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("axum10-{tag}-{}-{nanos}", std::process::id())
}

struct TestServer {
    addr: SocketAddr,
    shutdown: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(state: AppState) -> Self {
        let app = build_router(state);
        let (addr_tx, addr_rx) = mpsc::channel();
        let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
        let handle = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime test");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind port test");
                addr_tx
                    .send(listener.local_addr().expect("alamat listener"))
                    .expect("kirim alamat");
                let shutdown = async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = shutdown_rx.recv();
                    })
                    .await;
                };
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(shutdown)
                .await
                .expect("server test berhenti tanpa error");
            });
        });
        let addr = addr_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server test siap");
        Self {
            addr,
            shutdown: Some(shutdown_tx),
            thread: Some(handle),
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|err| {
            panic!(
                "body bukan JSON ({err}): status={} body={}",
                self.status, self.body
            )
        })
    }
}

fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
) -> Reply {
    let payload = body.map(Value::to_string);
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    let mut has_content_type = false;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        raw.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(payload) = &payload {
        if !has_content_type {
            raw.push_str("Content-Type: application/json\r\n");
        }
        raw.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    } else {
        raw.push_str("Content-Length: 0\r\n");
    }
    raw.push_str("\r\n");
    if let Some(payload) = &payload {
        raw.push_str(payload);
    }

    let mut stream = TcpStream::connect(addr).expect("koneksi ke server test");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("set timeout");
    stream
        .write_all(raw.as_bytes())
        .expect("kirim request test");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("baca response");
    let text = String::from_utf8(response).expect("response UTF-8");
    let (head, body) = text.split_once("\r\n\r\n").expect("response terpisah");
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|value| value.parse().ok())
        .expect("status numerik");
    Reply {
        status,
        body: body.to_owned(),
    }
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn register(addr: SocketAddr, full_name: &str, email: &str) -> Reply {
    request(
        addr,
        "POST",
        "/api/v1/auth/register",
        &[],
        Some(&json!({
            "fullName": full_name,
            "email": email,
            "password": PASSWORD,
        })),
    )
}

fn login(addr: SocketAddr, email: &str) -> String {
    let reply = request(
        addr,
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": email, "password": PASSWORD })),
    );
    assert_eq!(reply.status, 200, "login {email}: body={}", reply.body);
    reply.json()["accessToken"]
        .as_str()
        .expect("accessToken login")
        .to_owned()
}

fn auth_header(token: &str) -> String {
    bearer(token)
}

fn register_and_login(addr: SocketAddr, prefix: &str, tag: &str) -> (String, String) {
    let email = format!("{prefix}-{tag}@example.com");
    let registered = register(addr, "Pengguna Uji", &email);
    assert_eq!(
        registered.status, 201,
        "register {tag}: body={}",
        registered.body
    );
    let token = login(addr, &email);
    (email, token)
}

async fn setup(rate_limit_max: usize) -> Option<(TestServer, Arc<SqlxPool>, String)> {
    let (database_url, cert_path) = common::optional_test_database_tls("axum_orders_finance")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "axum_orders_finance",
            "TEST_DATABASE_URL memakai sslmode=disable (SQLx wajib TLS)",
        );
        return None;
    }

    let mut values = HashMap::new();
    values.insert("DATABASE_URL".to_owned(), database_url);
    values.insert("DATABASE_SSL_ROOT_CERT".to_owned(), cert_path);
    values.insert("JWT_SECRET".to_owned(), JWT_SECRET.to_owned());
    values.insert("REFRESH_TOKEN_TTL_DAYS".to_owned(), "1".to_owned());
    values.insert("COOKIE_SECURE".to_owned(), "false".to_owned());
    values.insert(
        "ALLOWED_ORIGINS".to_owned(),
        "http://localhost:5173".to_owned(),
    );
    values.insert("AUTH_RATE_LIMIT_MAX".to_owned(), rate_limit_max.to_string());
    values.insert("AUTH_RATE_LIMIT_WINDOW_SECS".to_owned(), "60".to_owned());
    values.insert("LOG_LEVEL".to_owned(), "error".to_owned());
    let config = Config::from_lookup(|name| values.get(name).cloned()).expect("config test valid");
    let pool_config = SqlxPoolConfig::from_config(&config).expect("config pool valid");
    let pool = Arc::new(
        SqlxPool::connect(pool_config)
            .await
            .expect("koneksi SQLx ke database test harus berhasil"),
    );
    pool.health_check()
        .await
        .expect("health check database test harus berhasil");

    let migration_applied: Option<String> = sqlx::query_scalar(
        "SELECT version FROM schema_migrations \
         WHERE version = '0010_stock_movement_actor_store_members.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0010");
    assert!(
        migration_applied.is_some(),
        "migrasi 0010 belum diterapkan; jalankan `cargo run --bin migrasi`/`migrate` pada database test"
    );

    let state = AppState::from_config(&config, Arc::clone(&pool)).expect("AppState produksi");
    let server = TestServer::start(state);
    Some((server, pool, unique_prefix("flow")))
}

async fn category_id(pool: &SqlxPool) -> i16 {
    sqlx::query_scalar("SELECT id FROM store_categories WHERE code = 'fashion'")
        .fetch_one(pool.pool())
        .await
        .expect("kategori fashion hasil seed harus ada")
}

fn post_store(addr: SocketAddr, token: &str, name: &str, category_id: i16) -> Reply {
    let auth = auth_header(token);
    request(
        addr,
        "POST",
        "/api/v1/stores",
        &[("Authorization", &auth)],
        Some(&json!({ "name": name, "categoryId": category_id })),
    )
}

async fn create_store_via_api(
    addr: SocketAddr,
    token: &str,
    name: &str,
    category_id: i16,
) -> String {
    let reply = post_store(addr, token, name, category_id);
    assert_eq!(reply.status, 201, "buat toko: body={}", reply.body);
    reply.json()["store"]["id"]
        .as_str()
        .expect("store id")
        .to_owned()
}

async fn user_id(pool: &SqlxPool, email: &str) -> String {
    sqlx::query_scalar("SELECT id::text FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(pool.pool())
        .await
        .expect("id pengguna uji")
}

async fn seed_membership(pool: &SqlxPool, user_id: &str, store_id: &str, role: &str) {
    sqlx::query(
        "INSERT INTO store_members (user_id, store_id, role) VALUES ($1::uuid, $2::uuid, $3)",
    )
    .bind(user_id)
    .bind(store_id)
    .bind(role)
    .execute(pool.pool())
    .await
    .expect("seed membership uji");
}

async fn seed_product(
    pool: &SqlxPool,
    store_id: &str,
    sku: &str,
    price: i64,
    quantity: i32,
) -> String {
    let product_id: String = sqlx::query_scalar(
        "INSERT INTO products (store_id, sku, name, price) \
         VALUES ($1::uuid, $2, $3, $4) RETURNING id::text",
    )
    .bind(store_id)
    .bind(sku)
    .bind(format!("Produk {sku}"))
    .bind(price)
    .fetch_one(pool.pool())
    .await
    .expect("seed produk uji");
    sqlx::query(
        "INSERT INTO inventory (product_id, quantity, reorder_level) VALUES ($1::uuid, $2, 0)",
    )
    .bind(&product_id)
    .bind(quantity)
    .execute(pool.pool())
    .await
    .expect("seed inventory uji");
    product_id
}

async fn default_account(pool: &SqlxPool, store_id: &str) -> String {
    sqlx::query_scalar(
        "SELECT id::text FROM financial_accounts \
         WHERE store_id = $1::uuid AND is_default = true",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("akun default toko")
}

fn order_payload(product_id: &str, quantity: i64, payment_account_id: &str) -> Value {
    json!({
        "customerName": "Pelanggan Uji",
        "customerPhone": "08123456789",
        "customerAddress": "Jl. Uji 1",
        "paymentAccountId": payment_account_id,
        "items": [{ "productId": product_id, "quantity": quantity }],
    })
}

fn create_order_http(addr: SocketAddr, token: &str, store_id: &str, payload: &Value) -> Reply {
    let auth = auth_header(token);
    request(
        addr,
        "POST",
        &format!("/api/v1/stores/{store_id}/orders"),
        &[("Authorization", &auth)],
        Some(payload),
    )
}

fn patch_order_http(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    order_id: &str,
    payload: &Value,
) -> Reply {
    let auth = auth_header(token);
    request(
        addr,
        "PATCH",
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
        &[("Authorization", &auth)],
        Some(payload),
    )
}

async fn cleanup_store(pool: &SqlxPool, store_id: &str) {
    for statement in [
        "DELETE FROM financial_cash_movements WHERE store_id = $1::uuid",
        "DELETE FROM financial_transactions WHERE store_id = $1::uuid",
        "DELETE FROM stock_movements \
         WHERE product_id IN (SELECT id FROM products WHERE store_id = $1::uuid)",
        "DELETE FROM order_items \
         WHERE order_id IN (SELECT id FROM orders WHERE store_id = $1::uuid)",
        "DELETE FROM orders WHERE store_id = $1::uuid",
        "DELETE FROM financial_categories WHERE store_id = $1::uuid",
        "DELETE FROM financial_accounts WHERE store_id = $1::uuid",
        "DELETE FROM inventory \
         WHERE product_id IN (SELECT id FROM products WHERE store_id = $1::uuid)",
        "DELETE FROM products WHERE store_id = $1::uuid",
        "DELETE FROM store_members WHERE store_id = $1::uuid",
        "DELETE FROM stores WHERE id = $1::uuid",
    ] {
        let _ = sqlx::query(statement)
            .bind(store_id)
            .execute(pool.pool())
            .await;
    }
}

async fn cleanup_users(pool: &SqlxPool, prefix: &str) {
    let pattern = format!("{prefix}%");
    let _ = sqlx::query("DELETE FROM users WHERE email LIKE $1")
        .bind(&pattern)
        .execute(pool.pool())
        .await;
}

async fn count_for_store(pool: &SqlxPool, table: &str, store_id: &str) -> i64 {
    let sql = match table {
        "financial_transactions" => {
            "SELECT count(*)::bigint FROM financial_transactions WHERE store_id = $1::uuid"
        }
        "financial_cash_movements" => {
            "SELECT count(*)::bigint FROM financial_cash_movements WHERE store_id = $1::uuid"
        }
        other => panic!("tabel tidak didukung: {other}"),
    };
    sqlx::query_scalar::<_, i64>(sql)
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung baris store")
}

async fn inventory_quantity(pool: &SqlxPool, product_id: &str) -> i32 {
    sqlx::query_scalar("SELECT quantity FROM inventory WHERE product_id = $1::uuid")
        .bind(product_id)
        .fetch_one(pool.pool())
        .await
        .expect("baca stok")
}

async fn wait_until_request_blocks(reply_rx: &mpsc::Receiver<(u16, String)>, label: &str) {
    tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(300)))
        .await
        .expect("sleep blocking");
    match reply_rx.try_recv() {
        Err(mpsc::TryRecvError::Empty) => {}
        Ok((status, body)) => {
            panic!("{label}: request selesai sebelum lock dilepas (status={status}, body={body})")
        }
        Err(mpsc::TryRecvError::Disconnected) => {
            panic!("{label}: thread request terputus sebelum lock dilepas")
        }
    }
}

fn spawn_patch_order(
    addr: SocketAddr,
    token: String,
    store_id: String,
    order_id: String,
    payload: Value,
) -> (mpsc::Receiver<(u16, String)>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let reply = patch_order_http(addr, &token, &store_id, &order_id, &payload);
        let _ = tx.send((reply.status, reply.body));
    });
    (rx, handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn store_creation_provisions_finance_and_rolls_back_on_failure() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let email = format!("{prefix}-owner@example.com");

    // Registrasi publik tidak membuat toko/membership secara implisit.
    let registered = register(server.addr, "Pemilik Toko", &email);
    assert_eq!(registered.status, 201, "body: {}", registered.body);
    let owner_id = user_id(&pool, &email).await;
    let legacy_store: Option<String> =
        sqlx::query_scalar("SELECT store_id::text FROM users WHERE id = $1::uuid")
            .bind(&owner_id)
            .fetch_one(pool.pool())
            .await
            .expect("baca users.store_id");
    assert_eq!(
        legacy_store, None,
        "user Axum baru tidak mengisi users.store_id"
    );
    let memberships_before: i64 =
        sqlx::query_scalar("SELECT count(*)::bigint FROM store_members WHERE user_id = $1::uuid")
            .bind(&owner_id)
            .fetch_one(pool.pool())
            .await
            .expect("hitung membership awal");
    assert_eq!(
        memberships_before, 0,
        "registrasi publik tidak membuat membership"
    );
    let token = login(server.addr, &email);

    let anonymous = request(
        server.addr,
        "POST",
        "/api/v1/stores",
        &[],
        Some(&json!({ "name": "Tanpa Auth", "categoryId": category })),
    );
    assert_eq!(anonymous.status, 401, "body: {}", anonymous.body);

    let blank_name = post_store(server.addr, &token, "   ", category);
    assert_eq!(blank_name.status, 400, "body: {}", blank_name.body);
    assert_eq!(blank_name.json()["error"]["code"], "VALIDATION_ERROR");

    let unknown_category = post_store(
        server.addr,
        &token,
        &format!("{prefix} Kategori Salah"),
        999,
    );
    assert_eq!(
        unknown_category.status, 400,
        "body: {}",
        unknown_category.body
    );

    let body_manipulation = {
        let auth = auth_header(&token);
        request(
            server.addr,
            "POST",
            "/api/v1/stores",
            &[("Authorization", &auth)],
            Some(&json!({
                "name": format!("{prefix} Manipulasi"),
                "categoryId": category,
                "role": "owner",
            })),
        )
    };
    assert_eq!(
        body_manipulation.status, 400,
        "body: {}",
        body_manipulation.body
    );

    let store_name = format!("{prefix} Toko Utama");
    let created = post_store(server.addr, &token, &store_name, category);
    assert_eq!(created.status, 201, "body: {}", created.body);
    let created_json = created.json();
    let store_id = created_json["store"]["id"]
        .as_str()
        .expect("store id")
        .to_owned();
    assert_eq!(created_json["store"]["name"], store_name);
    assert_eq!(created_json["store"]["categoryId"], category);
    assert_eq!(created_json["membership"]["role"], "owner");

    let owner_role: String = sqlx::query_scalar(
        "SELECT role FROM store_members WHERE user_id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&owner_id)
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("membership owner hasil create store");
    assert_eq!(owner_role, "owner");

    let income_defaults: Vec<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT name, transaction_type, is_system, is_default, is_active \
         FROM financial_categories WHERE store_id = $1::uuid ORDER BY name",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("default kategori finansial");
    assert_eq!(
        income_defaults,
        vec![
            ("Other".to_owned(), "expense".to_owned(), true, false, true),
            (
                "Penjualan".to_owned(),
                "income".to_owned(),
                true,
                true,
                true
            ),
        ]
    );

    let account_defaults: Vec<(String, String, bool, bool)> = sqlx::query_as(
        "SELECT name, account_type, is_default, is_active \
         FROM financial_accounts WHERE store_id = $1::uuid",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("default akun finansial");
    assert_eq!(
        account_defaults,
        vec![("Kas".to_owned(), "cash".to_owned(), true, true)]
    );

    let detail = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_id}"),
        &[("Authorization", &auth_header(&token))],
        None,
    );
    assert_eq!(detail.status, 200, "body: {}", detail.body);
    assert_eq!(detail.json()["membership"]["role"], "owner");

    // Kegagalan provisioning default (di dalam transaksi yang sama) harus
    // me-rollback toko dan membership owner.
    let fail_name = format!("{prefix} Gagal Provision");
    let escaped = fail_name.replace('\'', "''");
    let create_function = format!(
        "CREATE OR REPLACE FUNCTION axum10_fail_provision_defaults() RETURNS trigger \
         LANGUAGE plpgsql AS $$ \
         BEGIN \
             IF EXISTS ( \
                 SELECT 1 FROM stores WHERE id = NEW.store_id AND name = '{escaped}' \
             ) THEN \
                 RAISE EXCEPTION 'forced provisioning failure'; \
             END IF; \
             RETURN NEW; \
         END; \
         $$"
    );
    sqlx::query(&create_function)
        .execute(pool.pool())
        .await
        .expect("buat fungsi trigger uji provisioning");
    sqlx::query(
        "CREATE TRIGGER axum10_fail_provision_defaults_trg \
         BEFORE INSERT ON financial_categories \
         FOR EACH ROW EXECUTE FUNCTION axum10_fail_provision_defaults()",
    )
    .execute(pool.pool())
    .await
    .expect("pasang trigger uji provisioning");

    let failed = post_store(server.addr, &token, &fail_name, category);

    let _ = sqlx::query(
        "DROP TRIGGER IF EXISTS axum10_fail_provision_defaults_trg ON financial_categories",
    )
    .execute(pool.pool())
    .await;
    let _ = sqlx::query("DROP FUNCTION IF EXISTS axum10_fail_provision_defaults()")
        .execute(pool.pool())
        .await;

    assert_eq!(failed.status, 500, "body: {}", failed.body);
    assert_eq!(failed.json()["error"]["code"], "INTERNAL_ERROR");

    let failed_stores: i64 =
        sqlx::query_scalar("SELECT count(*)::bigint FROM stores WHERE name = $1")
            .bind(&fail_name)
            .fetch_one(pool.pool())
            .await
            .expect("hitung toko gagal");
    assert_eq!(failed_stores, 0, "toko gagal harus di-rollback");
    let memberships_after: i64 =
        sqlx::query_scalar("SELECT count(*)::bigint FROM store_members WHERE user_id = $1::uuid")
            .bind(&owner_id)
            .fetch_one(pool.pool())
            .await
            .expect("hitung membership setelah kegagalan");
    assert_eq!(memberships_after, 1, "membership gagal harus di-rollback");
    let orphan_defaults: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_categories fc \
         JOIN stores s ON s.id = fc.store_id WHERE s.name = $1",
    )
    .bind(&fail_name)
    .fetch_one(pool.pool())
    .await
    .expect("hitung default finansial toko gagal");
    assert_eq!(orphan_defaults, 0);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn order_routes_enforce_role_matrix_and_tenant_isolation() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;

    let (owner_a_email, owner_a) = register_and_login(server.addr, &prefix, "owner-a");
    let (owner_b_email, owner_b) = register_and_login(server.addr, &prefix, "owner-b");
    let (staff_email, staff) = register_and_login(server.addr, &prefix, "staff-a");
    let (outsider_email, outsider) = register_and_login(server.addr, &prefix, "outsider");

    let store_a =
        create_store_via_api(server.addr, &owner_a, &format!("{prefix} Toko A"), category).await;
    let store_b =
        create_store_via_api(server.addr, &owner_b, &format!("{prefix} Toko B"), category).await;

    let owner_a_id = user_id(&pool, &owner_a_email).await;
    let owner_b_id = user_id(&pool, &owner_b_email).await;
    let staff_id = user_id(&pool, &staff_email).await;
    let outsider_id = user_id(&pool, &outsider_email).await;

    seed_membership(&pool, &staff_id, &store_a, "staff").await;
    let _ = owner_a_id;

    let product_a = seed_product(&pool, &store_a, "PROD-A", 150_000, 10).await;
    let product_b = seed_product(&pool, &store_b, "PROD-B", 90_000, 10).await;
    let account_a = default_account(&pool, &store_a).await;
    let account_b = default_account(&pool, &store_b).await;

    // Tanpa token → 401 untuk keempat operasi.
    let order_path = format!("/api/v1/stores/{store_a}/orders");
    for (method, path, body) in [
        ("GET", order_path.clone(), None),
        (
            "POST",
            order_path.clone(),
            Some(order_payload(&product_a, 1, &account_a)),
        ),
        (
            "GET",
            format!("{order_path}/00000000-0000-4000-8000-000000000001"),
            None,
        ),
        (
            "PATCH",
            format!("{order_path}/00000000-0000-4000-8000-000000000001"),
            Some(json!({ "notes": "tanpa token" })),
        ),
    ] {
        let reply = request(server.addr, method, &path, &[], body.as_ref());
        assert_eq!(
            reply.status, 401,
            "{method} {path} tanpa token: body={}",
            reply.body
        );
    }

    // Owner A membuat order di toko A.
    let created = create_order_http(
        server.addr,
        &owner_a,
        &store_a,
        &order_payload(&product_a, 2, &account_a),
    );
    assert_eq!(created.status, 201, "body: {}", created.body);
    let created_json = created.json();
    let order_a = created_json["id"].as_str().expect("order id").to_owned();
    assert_eq!(created_json["orderNumber"], "INV-1");
    assert_eq!(created_json["status"], "pending");
    assert_eq!(created_json["paymentStatus"], "unpaid");
    assert_eq!(created_json["totalAmount"], 300_000);
    assert_eq!(created_json["items"][0]["sku"], "PROD-A");
    assert_eq!(created_json["items"][0]["lineTotal"], 300_000);

    // Staff: list/detail diizinkan; create/update ditolak 403.
    let staff_list = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders"),
        &[("Authorization", &auth_header(&staff))],
        None,
    );
    assert_eq!(staff_list.status, 200, "body: {}", staff_list.body);
    let staff_list_json = staff_list.json();
    assert_eq!(staff_list_json["meta"]["total"], 1);
    assert_eq!(staff_list_json["data"][0]["id"], order_a);
    assert_eq!(staff_list_json["data"][0]["itemCount"], 2);

    let staff_detail = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders/{order_a}"),
        &[("Authorization", &auth_header(&staff))],
        None,
    );
    assert_eq!(staff_detail.status, 200, "body: {}", staff_detail.body);
    assert_eq!(staff_detail.json()["id"], order_a);

    let staff_create = create_order_http(
        server.addr,
        &staff,
        &store_a,
        &order_payload(&product_a, 1, &account_a),
    );
    assert_eq!(staff_create.status, 403, "body: {}", staff_create.body);
    assert_eq!(staff_create.json()["error"]["code"], "FORBIDDEN");

    let staff_update = patch_order_http(
        server.addr,
        &staff,
        &store_a,
        &order_a,
        &json!({ "status": "waiting_qc" }),
    );
    assert_eq!(staff_update.status, 403, "body: {}", staff_update.body);
    assert_eq!(staff_update.json()["error"]["code"], "FORBIDDEN");

    // Staff tetap bisa membaca setelah owner melakukan transisi non-completion.
    let owner_update = patch_order_http(
        server.addr,
        &owner_a,
        &store_a,
        &order_a,
        &json!({ "status": "waiting_qc" }),
    );
    assert_eq!(owner_update.status, 200, "body: {}", owner_update.body);
    assert_eq!(owner_update.json()["status"], "waiting_qc");

    // Non-member menerima 404 pada seluruh operasi order toko A.
    for (label, method, path, body) in [
        (
            "outsider list",
            "GET",
            format!("/api/v1/stores/{store_a}/orders"),
            None,
        ),
        (
            "outsider create",
            "POST",
            format!("/api/v1/stores/{store_a}/orders"),
            Some(order_payload(&product_a, 1, &account_a)),
        ),
        (
            "outsider detail",
            "GET",
            format!("/api/v1/stores/{store_a}/orders/{order_a}"),
            None,
        ),
        (
            "outsider update non-completion",
            "PATCH",
            format!("/api/v1/stores/{store_a}/orders/{order_a}"),
            Some(json!({ "notes": "tidak boleh" })),
        ),
        (
            "owner B ke toko A list",
            "GET",
            format!("/api/v1/stores/{store_a}/orders"),
            None,
        ),
        (
            "owner B ke toko A create",
            "POST",
            format!("/api/v1/stores/{store_a}/orders"),
            Some(order_payload(&product_a, 1, &account_a)),
        ),
        (
            "owner B ke toko A detail",
            "GET",
            format!("/api/v1/stores/{store_a}/orders/{order_a}"),
            None,
        ),
        (
            "owner B ke toko A update",
            "PATCH",
            format!("/api/v1/stores/{store_a}/orders/{order_a}"),
            Some(json!({ "status": "cancelled" })),
        ),
    ] {
        let token = if label.starts_with("outsider") {
            &outsider
        } else {
            &owner_b
        };
        let auth = auth_header(token);
        let reply = request(
            server.addr,
            method,
            &path,
            &[("Authorization", &auth)],
            body.as_ref(),
        );
        assert_eq!(reply.status, 404, "{label}: body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "NOT_FOUND");
    }

    // Order di toko B tidak dapat diakses dari toko A dan sebaliknya.
    let order_b_reply = create_order_http(
        server.addr,
        &owner_b,
        &store_b,
        &order_payload(&product_b, 1, &account_b),
    );
    assert_eq!(order_b_reply.status, 201, "body: {}", order_b_reply.body);
    let order_b = order_b_reply.json()["id"]
        .as_str()
        .expect("order B id")
        .to_owned();

    for (label, token, store, order) in [
        (
            "owner B membaca order A via toko B",
            &owner_b,
            &store_b,
            &order_a,
        ),
        (
            "owner A membaca order B via toko A",
            &owner_a,
            &store_a,
            &order_b,
        ),
    ] {
        let auth = auth_header(token);
        let detail = request(
            server.addr,
            "GET",
            &format!("/api/v1/stores/{store}/orders/{order}"),
            &[("Authorization", &auth)],
            None,
        );
        assert_eq!(detail.status, 404, "{label} detail: body={}", detail.body);
        assert_eq!(detail.json()["error"]["code"], "NOT_FOUND");

        let update = patch_order_http(server.addr, token, store, order, &json!({ "notes": label }));
        assert_eq!(update.status, 404, "{label} update: body={}", update.body);
        assert_eq!(update.json()["error"]["code"], "NOT_FOUND");
    }

    let missing_order = "00000000-0000-4000-8000-000000000999";
    let missing = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders/{missing_order}"),
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(missing.status, 404, "body: {}", missing.body);
    assert_eq!(missing.json()["error"]["code"], "NOT_FOUND");

    // Produk toko lain ditolak 404 saat create.
    let cross_store_product = create_order_http(
        server.addr,
        &owner_a,
        &store_a,
        &order_payload(&product_b, 1, &account_a),
    );
    assert_eq!(
        cross_store_product.status, 404,
        "body: {}",
        cross_store_product.body
    );
    assert_eq!(cross_store_product.json()["error"]["code"], "NOT_FOUND");

    // Manipulasi `storeId` di body ditolak; query string tidak mengganti tenant.
    let manipulated_body = {
        let auth = auth_header(&owner_a);
        let mut payload = order_payload(&product_a, 1, &account_a);
        payload["storeId"] = json!(store_b);
        request(
            server.addr,
            "POST",
            &format!("/api/v1/stores/{store_a}/orders"),
            &[("Authorization", &auth)],
            Some(&payload),
        )
    };
    assert_eq!(
        manipulated_body.status, 400,
        "body: {}",
        manipulated_body.body
    );
    assert_eq!(manipulated_body.json()["error"]["code"], "VALIDATION_ERROR");

    let query_ignored = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders?storeId={store_b}"),
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(query_ignored.status, 200, "body: {}", query_ignored.body);
    let query_json = query_ignored.json();
    assert_eq!(query_json["meta"]["total"], 1);
    assert_eq!(query_json["data"][0]["id"], order_a);

    let query_cannot_bypass = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders?storeId={store_b}"),
        &[("Authorization", &auth_header(&owner_b))],
        None,
    );
    assert_eq!(query_cannot_bypass.status, 404);

    // Filter daftar dan validasi query.
    let filtered = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders?status=waiting_qc&search=INV-1"),
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(filtered.status, 200, "body: {}", filtered.body);
    assert_eq!(filtered.json()["meta"]["total"], 1);

    let invalid_status = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders?status=entah"),
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(invalid_status.status, 400, "body: {}", invalid_status.body);
    assert_eq!(
        invalid_status.json()["error"]["fields"]["status"],
        "Status pesanan tidak valid."
    );

    let invalid_uuid = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/orders/bukan-uuid"),
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(invalid_uuid.status, 400, "body: {}", invalid_uuid.body);

    let invalid_store_uuid = request(
        server.addr,
        "GET",
        "/api/v1/stores/bukan-uuid/orders",
        &[("Authorization", &auth_header(&owner_a))],
        None,
    );
    assert_eq!(invalid_store_uuid.status, 400);

    let _ = (outsider_id, owner_b_id);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_order_lifecycle_records_income_and_payment_inflow() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let (owner_email, owner) = register_and_login(server.addr, &prefix, "owner");
    let owner_id = user_id(&pool, &owner_email).await;
    let store_id = create_store_via_api(
        server.addr,
        &owner,
        &format!("{prefix} Toko Order"),
        category,
    )
    .await;
    let product_id = seed_product(&pool, &store_id, "PROD-FIN", 150_000, 10).await;
    let account_id = default_account(&pool, &store_id).await;

    // Order 1: dibayar sebelum completion, lalu dikirim, lalu selesai.
    let created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&product_id, 2, &account_id),
    );
    assert_eq!(created.status, 201, "body: {}", created.body);
    let order_1 = created.json()["id"].as_str().expect("order id").to_owned();
    assert_eq!(inventory_quantity(&pool, &product_id).await, 10);

    let paid = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_1,
        &json!({ "paymentStatus": "paid", "status": "waiting_qc" }),
    );
    assert_eq!(paid.status, 200, "body: {}", paid.body);
    assert_eq!(paid.json()["paymentStatus"], "paid");
    assert!(paid.json()["paidAt"].is_string());

    for status in ["processing", "shipped"] {
        let reply = patch_order_http(
            server.addr,
            &owner,
            &store_id,
            &order_1,
            &json!({ "status": status }),
        );
        assert_eq!(reply.status, 200, "status {status}: body={}", reply.body);
    }
    assert_eq!(inventory_quantity(&pool, &product_id).await, 8);
    let sale_movement = sqlx::query_as::<_, (String, i32, String)>(
        "SELECT reason, delta, created_by::text FROM stock_movements \
         WHERE reference_id = $1::uuid",
    )
    .bind(&order_1)
    .fetch_one(pool.pool())
    .await
    .expect("stock movement sale harus ada untuk user tanpa users.store_id");
    assert_eq!(sale_movement, ("sale".to_owned(), -2, owner_id.clone()));
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        0
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        0
    );

    let completed = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_1,
        &json!({ "status": "completed" }),
    );
    assert_eq!(completed.status, 200, "body: {}", completed.body);
    assert_eq!(completed.json()["status"], "completed");
    assert_eq!(inventory_quantity(&pool, &product_id).await, 8);
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        1
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        1
    );

    let income = sqlx::query_as::<_, (String, String, i64, String, String)>(
        "SELECT transaction_type, source_type, amount, status, created_by::text \
         FROM financial_transactions WHERE store_id = $1::uuid AND order_id = $2::uuid",
    )
    .bind(&store_id)
    .bind(&order_1)
    .fetch_one(pool.pool())
    .await
    .expect("transaksi income order 1");
    assert_eq!(
        income,
        (
            "income".to_owned(),
            "order_completion".to_owned(),
            300_000,
            "posted".to_owned(),
            owner_id.clone()
        )
    );

    let inflow = sqlx::query_as::<_, (String, i64, String, String, bool)>(
        "SELECT m.direction, m.amount, m.created_by::text, m.idempotency_key, \
                m.occurred_at = o.paid_at AS occurred_at_paid \
         FROM financial_cash_movements m \
         JOIN financial_transactions t ON t.id = m.transaction_id \
         JOIN orders o ON o.id = t.order_id \
         WHERE t.order_id = $1::uuid",
    )
    .bind(&order_1)
    .fetch_one(pool.pool())
    .await
    .expect("cash inflow order 1");
    assert_eq!(
        inflow,
        (
            "inflow".to_owned(),
            300_000,
            owner_id.clone(),
            format!("order:{order_1}:completion:inflow"),
            true
        )
    );

    // Retry completion ditolak dan tidak menambah income/inflow.
    let retry_complete = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_1,
        &json!({ "status": "completed" }),
    );
    assert_eq!(retry_complete.status, 409, "body: {}", retry_complete.body);
    assert_eq!(retry_complete.json()["error"]["code"], "INVALID_TRANSITION");
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        1
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        1
    );

    // Refund tidak membuat reversal/baris baru (refund accounting di luar scope).
    let refunded = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_1,
        &json!({ "paymentStatus": "refunded" }),
    );
    assert_eq!(refunded.status, 200, "body: {}", refunded.body);
    assert_eq!(refunded.json()["paymentStatus"], "refunded");
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        1
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        1
    );

    // Order 2: completion saat unpaid, lalu pembayaran setelah completion.
    let created_2 = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&product_id, 1, &account_id),
    );
    assert_eq!(created_2.status, 201, "body: {}", created_2.body);
    let order_2 = created_2.json()["id"]
        .as_str()
        .expect("order id")
        .to_owned();
    for status in ["waiting_qc", "processing", "shipped", "completed"] {
        let reply = patch_order_http(
            server.addr,
            &owner,
            &store_id,
            &order_2,
            &json!({ "status": status }),
        );
        assert_eq!(reply.status, 200, "status {status}: body={}", reply.body);
    }
    assert_eq!(inventory_quantity(&pool, &product_id).await, 7);
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        2
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        1
    );

    let paid_after_completion = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_2,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(
        paid_after_completion.status, 200,
        "body: {}",
        paid_after_completion.body
    );
    assert_eq!(paid_after_completion.json()["paymentStatus"], "paid");
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        2
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        2
    );
    let second_inflow = sqlx::query_as::<_, (i64, bool, String)>(
        "SELECT m.amount, m.occurred_at = o.paid_at, m.idempotency_key \
         FROM financial_cash_movements m \
         JOIN financial_transactions t ON t.id = m.transaction_id \
         JOIN orders o ON o.id = t.order_id \
         WHERE t.order_id = $1::uuid",
    )
    .bind(&order_2)
    .fetch_one(pool.pool())
    .await
    .expect("cash inflow order 2");
    assert_eq!(
        second_inflow,
        (150_000, true, format!("order:{order_2}:completion:inflow"))
    );

    // Retry pembayaran tidak membuat inflow kedua.
    let retry_paid = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_2,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(retry_paid.status, 409, "body: {}", retry_paid.body);
    assert_eq!(retry_paid.json()["error"]["code"], "INVALID_TRANSITION");
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        2
    );

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_order_failures_rollback_atomically() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let (_owner_email, owner) = register_and_login(server.addr, &prefix, "owner");
    let store_id = create_store_via_api(
        server.addr,
        &owner,
        &format!("{prefix} Toko Gagal"),
        category,
    )
    .await;
    let product_id = seed_product(&pool, &store_id, "PROD-ROLL", 100_000, 1).await;
    let account_id = default_account(&pool, &store_id).await;

    // Stok tidak cukup saat shipped → 409 dan seluruh perubahan rollback.
    let insufficient = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&product_id, 2, &account_id),
    );
    assert_eq!(insufficient.status, 201, "body: {}", insufficient.body);
    let insufficient_id = insufficient.json()["id"]
        .as_str()
        .expect("order id")
        .to_owned();
    for status in ["waiting_qc", "processing"] {
        let reply = patch_order_http(
            server.addr,
            &owner,
            &store_id,
            &insufficient_id,
            &json!({ "status": status }),
        );
        assert_eq!(reply.status, 200, "body: {}", reply.body);
    }
    let failed_ship = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &insufficient_id,
        &json!({ "status": "shipped" }),
    );
    assert_eq!(failed_ship.status, 409, "body: {}", failed_ship.body);
    assert_eq!(failed_ship.json()["error"]["code"], "INSUFFICIENT_STOCK");
    let detail = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_id}/orders/{insufficient_id}"),
        &[("Authorization", &auth_header(&owner))],
        None,
    );
    assert_eq!(detail.status, 200, "body: {}", detail.body);
    assert_eq!(detail.json()["status"], "processing");
    assert_eq!(inventory_quantity(&pool, &product_id).await, 1);
    let stock_rows: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM stock_movements WHERE reference_id = $1::uuid",
    )
    .bind(&insufficient_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung stock movement gagal");
    assert_eq!(stock_rows, 0);

    // Order total 0 ditolak saat completion dan status tetap shipped.
    let zero_total = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &json!({
            "customerName": "Pelanggan Nol",
            "paymentAccountId": account_id,
            "items": [{ "productId": product_id, "quantity": 1, "unitPrice": 0 }],
        }),
    );
    assert_eq!(zero_total.status, 201, "body: {}", zero_total.body);
    let zero_id = zero_total.json()["id"]
        .as_str()
        .expect("order id")
        .to_owned();
    assert_eq!(zero_total.json()["totalAmount"], 0);
    for status in ["waiting_qc", "processing", "shipped"] {
        let reply = patch_order_http(
            server.addr,
            &owner,
            &store_id,
            &zero_id,
            &json!({ "status": status }),
        );
        assert_eq!(reply.status, 200, "body: {}", reply.body);
    }
    let failed_complete = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &zero_id,
        &json!({ "status": "completed" }),
    );
    assert_eq!(
        failed_complete.status, 409,
        "body: {}",
        failed_complete.body
    );
    assert_eq!(
        failed_complete.json()["error"]["code"],
        "INVALID_TRANSITION"
    );
    let zero_detail = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_id}/orders/{zero_id}"),
        &[("Authorization", &auth_header(&owner))],
        None,
    );
    assert_eq!(zero_detail.json()["status"], "shipped");
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store_id).await,
        0
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store_id).await,
        0
    );

    // Transisi tidak valid (non-completion) ditolak tanpa efek samping.
    let invalid_transition = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &zero_id,
        &json!({ "status": "pending" }),
    );
    assert_eq!(
        invalid_transition.status, 409,
        "body: {}",
        invalid_transition.body
    );
    assert_eq!(
        invalid_transition.json()["error"]["code"],
        "INVALID_TRANSITION"
    );

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_membership_revocation_blocks_order_update() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let (owner_email, owner) = register_and_login(server.addr, &prefix, "owner");
    let owner_id = user_id(&pool, &owner_email).await;
    let store_id = create_store_via_api(
        server.addr,
        &owner,
        &format!("{prefix} Toko Konkuren"),
        category,
    )
    .await;
    let product_id = seed_product(&pool, &store_id, "PROD-RACE", 50_000, 5).await;
    let account_id = default_account(&pool, &store_id).await;
    let created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&product_id, 1, &account_id),
    );
    assert_eq!(created.status, 201, "body: {}", created.body);
    let order_id = created.json()["id"].as_str().expect("order id").to_owned();

    // Revocation di transaksi terpisah memegang lock baris store_members.
    let mut revocation = pool.pool().begin().await.expect("begin revocation");
    let deleted =
        sqlx::query("DELETE FROM store_members WHERE user_id = $1::uuid AND store_id = $2::uuid")
            .bind(&owner_id)
            .bind(&store_id)
            .execute(&mut *revocation)
            .await
            .expect("hapus membership dalam transaksi");
    assert_eq!(deleted.rows_affected(), 1);

    let (reply_rx, handle) = spawn_patch_order(
        server.addr,
        owner.clone(),
        store_id.clone(),
        order_id.clone(),
        json!({ "status": "waiting_qc" }),
    );
    wait_until_request_blocks(&reply_rx, "revocation order").await;
    revocation.commit().await.expect("commit revocation");

    let (status, body) = reply_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("response PATCH order setelah revocation commit");
    handle.join().expect("thread PATCH order");
    assert_eq!(status, 404, "body: {body}");
    let parsed: Value = serde_json::from_str(&body).expect("body JSON");
    assert_eq!(parsed["error"]["code"], "NOT_FOUND");

    let order_status: String = sqlx::query_scalar("SELECT status FROM orders WHERE id = $1::uuid")
        .bind(&order_id)
        .fetch_one(pool.pool())
        .await
        .expect("baca status order setelah revocation");
    assert_eq!(order_status, "pending");

    let after_revocation = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_id,
        &json!({ "notes": "tetap tidak boleh" }),
    );
    assert_eq!(
        after_revocation.status, 404,
        "body: {}",
        after_revocation.body
    );
    let stock_rows: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM stock_movements WHERE reference_id = $1::uuid",
    )
    .bind(&order_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung stock movement");
    assert_eq!(stock_rows, 0);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}
