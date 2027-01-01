//! Integration test FIN-06 melalui router Axum aktif dan PostgreSQL nyata:
//! pemilihan akun pembayaran order, validasi akun tenant-scoped/aktif,
//! perubahan akun sebelum pembayaran, penggunaan akun order pada cash inflow
//! FIN-02, fallback order historis, rollback, serta serialisasi konkurensi.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0013`.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tech_league_backend::api::AppState;
use tech_league_backend::api::router::build_router;
use tech_league_backend::config::Config;
use tech_league_backend::db::sqlx_pool::{SqlxPool, SqlxPoolConfig};

const JWT_SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "kata-sandi-kuat-10";

static PREFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = PREFIX_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("fin06-{tag}-{}-{nanos}-{counter}", std::process::id())
}

struct TestServer {
    addr: SocketAddr,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(state: AppState) -> Self {
        let app = build_router(state);
        let (addr_tx, addr_rx) = mpsc::channel();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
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
                    let _ = shutdown_rx.await;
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

    fn error_code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .unwrap_or_else(|| {
                panic!(
                    "error.code tidak ada: status={} body={}",
                    self.status, self.body
                )
            })
            .to_owned()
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
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("set timeout");
    stream
        .write_all(raw.as_bytes())
        .expect("kirim request test");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("baca response");
    let text = String::from_utf8(response).expect("response UTF-8");
    let (head, body) = text.split_once("\r\n\r\n").expect("response terpisah");
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|value| value.parse().ok())
        .expect("status numerik");
    Reply {
        status,
        body: body.to_owned(),
    }
}

fn auth_get(addr: SocketAddr, token: &str, path: &str) -> Reply {
    let auth = format!("Bearer {token}");
    request(addr, "GET", path, &[("Authorization", &auth)], None)
}

fn auth_post(addr: SocketAddr, token: &str, path: &str, body: &Value) -> Reply {
    let auth = format!("Bearer {token}");
    request(addr, "POST", path, &[("Authorization", &auth)], Some(body))
}

fn auth_patch(addr: SocketAddr, token: &str, path: &str, body: &Value) -> Reply {
    let auth = format!("Bearer {token}");
    request(addr, "PATCH", path, &[("Authorization", &auth)], Some(body))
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

async fn setup() -> Option<(TestServer, Arc<SqlxPool>, String)> {
    let (database_url, cert_path) =
        common::optional_test_database_tls("fin06_order_payment_accounts")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin06_order_payment_accounts",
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
    values.insert("AUTH_RATE_LIMIT_MAX".to_owned(), "1000".to_owned());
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
         WHERE version = '0013_order_payment_account_selection.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0013");
    assert!(
        migration_applied.is_some(),
        "migrasi 0013 belum diterapkan; jalankan `cargo run --bin migrate` pada database test"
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

async fn register_and_login(addr: SocketAddr, email: &str) -> (String, String) {
    let reply = register(addr, "Pengguna Uji", email);
    assert_eq!(reply.status, 201, "register {email}: body={}", reply.body);
    let user_id = reply.json()["user"]["id"]
        .as_str()
        .expect("user id")
        .to_owned();
    let token = login(addr, email);
    (user_id, token)
}

async fn create_store(addr: SocketAddr, token: &str, category_id: i16, name: &str) -> String {
    let reply = auth_post(
        addr,
        token,
        "/api/v1/stores",
        &json!({ "name": name, "categoryId": category_id }),
    );
    assert_eq!(reply.status, 201, "buat toko: body={}", reply.body);
    reply.json()["store"]["id"]
        .as_str()
        .expect("store id")
        .to_owned()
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

async fn create_account(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    name: &str,
    account_type: &str,
) -> String {
    let reply = auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/financial-accounts"),
        &json!({ "name": name, "accountType": account_type }),
    );
    assert_eq!(reply.status, 201, "buat akun: body={}", reply.body);
    reply.json()["account"]["id"]
        .as_str()
        .expect("id akun")
        .to_owned()
}

async fn seed_product(
    pool: &SqlxPool,
    store_id: &str,
    sku: &str,
    price: i64,
    quantity: i64,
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

fn order_payload(product_id: &str, quantity: i64, payment_account_id: Option<&str>) -> Value {
    let mut payload = json!({
        "customerName": "Pelanggan Uji",
        "customerPhone": "08123456789",
        "customerAddress": "Jl. Uji 1",
        "items": [{ "productId": product_id, "quantity": quantity }],
    });
    if let Some(account_id) = payment_account_id {
        payload["paymentAccountId"] = json!(account_id);
    }
    payload
}

fn create_order_http(addr: SocketAddr, token: &str, store_id: &str, payload: &Value) -> Reply {
    auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/orders"),
        payload,
    )
}

fn patch_order_http(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    order_id: &str,
    payload: &Value,
) -> Reply {
    auth_patch(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
        payload,
    )
}

fn create_order_ok(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    product_id: &str,
    account_id: &str,
) -> String {
    let reply = create_order_http(
        addr,
        token,
        store_id,
        &order_payload(product_id, 2, Some(account_id)),
    );
    assert_eq!(reply.status, 201, "create order: {}", reply.body);
    reply.json()["id"].as_str().expect("order id").to_owned()
}

fn advance_status(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    order_id: &str,
    target: &str,
) -> Reply {
    patch_order_http(
        addr,
        token,
        store_id,
        order_id,
        &json!({ "status": target }),
    )
}

fn advance_to_shipped(addr: SocketAddr, token: &str, store_id: &str, order_id: &str) {
    for target in ["waiting_qc", "processing", "shipped"] {
        let reply = advance_status(addr, token, store_id, order_id, target);
        assert_eq!(reply.status, 200, "status {target}: body={}", reply.body);
    }
}

async fn order_count(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM orders WHERE store_id = $1::uuid")
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung order")
}

async fn order_item_count(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM order_items oi \
         JOIN orders o ON o.id = oi.order_id WHERE o.store_id = $1::uuid",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung item order")
}

async fn count_for_store(pool: &SqlxPool, table: &str, store_id: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table} WHERE store_id = $1::uuid");
    sqlx::query_scalar(&sql)
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung row toko")
}

async fn inflow_accounts(pool: &SqlxPool, order_id: &str) -> Vec<(String, i64, Option<String>)> {
    sqlx::query_as(
        "SELECT m.account_id::text, m.amount, m.idempotency_key \
         FROM financial_cash_movements m \
         JOIN financial_transactions t ON t.id = m.transaction_id \
         WHERE t.order_id = $1::uuid ORDER BY m.created_at ASC",
    )
    .bind(order_id)
    .fetch_all(pool.pool())
    .await
    .expect("baca cash inflow order")
}

async fn order_income_summary(pool: &SqlxPool, order_id: &str) -> (i64, String, String) {
    sqlx::query_as(
        "SELECT t.amount, t.transaction_type, t.source_type \
         FROM financial_transactions t WHERE t.order_id = $1::uuid",
    )
    .bind(order_id)
    .fetch_one(pool.pool())
    .await
    .expect("baca transaksi income order")
}

async fn cleanup_store(pool: &SqlxPool, store_id: &str) {
    for statement in [
        "DELETE FROM financial_cash_movements WHERE store_id = $1::uuid",
        "DELETE FROM financial_transactions WHERE store_id = $1::uuid",
        "DELETE FROM stock_movements WHERE store_id = $1::uuid",
        "DELETE FROM order_items WHERE order_id IN (SELECT id FROM orders WHERE store_id = $1::uuid)",
        "DELETE FROM orders WHERE store_id = $1::uuid",
        "DELETE FROM inventory WHERE product_id IN (SELECT id FROM products WHERE store_id = $1::uuid)",
        "DELETE FROM products WHERE store_id = $1::uuid",
        "DELETE FROM financial_accounts WHERE store_id = $1::uuid",
        "DELETE FROM financial_categories WHERE store_id = $1::uuid",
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_order_persists_active_account_and_rejects_invalid_inputs() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let outsider_email = format!("{prefix}-outsider@example.com");
    let (_, owner) = register_and_login(addr, &owner_email).await;
    let (staff_id, staff) = register_and_login(addr, &staff_email).await;
    let (_, outsider) = register_and_login(addr, &outsider_email).await;
    let store_a = create_store(addr, &owner, category, "Toko FIN-06 A").await;
    let store_b = create_store(addr, &owner, category, "Toko FIN-06 B").await;
    seed_membership(&pool, &staff_id, &store_a, "staff").await;

    let cash_id = default_account(&pool, &store_a).await;
    let bank_id = create_account(addr, &owner, &store_a, "Rekening Operasional", "bank").await;
    let ewallet_id = create_account(addr, &owner, &store_a, "Dompet Digital", "ewallet").await;
    let inactive_id = create_account(addr, &owner, &store_a, "Akun Nonaktif", "bank").await;
    sqlx::query("UPDATE financial_accounts SET is_active = false WHERE id = $1::uuid")
        .bind(&inactive_id)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan akun uji");
    let other_store_account = default_account(&pool, &store_b).await;

    let product = seed_product(&pool, &store_a, "FIN06-A", 75_000, 50).await;

    for (account_id, expected_name, expected_type) in [
        (cash_id.as_str(), "Kas", "cash"),
        (bank_id.as_str(), "Rekening Operasional", "bank"),
        (ewallet_id.as_str(), "Dompet Digital", "ewallet"),
    ] {
        let created = create_order_http(
            addr,
            &owner,
            &store_a,
            &order_payload(&product, 1, Some(account_id)),
        );
        assert_eq!(
            created.status, 201,
            "create {expected_type}: {}",
            created.body
        );
        let order = created.json();
        assert_eq!(order["status"], "pending");
        assert_eq!(order["paymentStatus"], "unpaid");
        assert_eq!(order["paymentAccountId"], account_id);
        assert_eq!(order["paymentAccount"]["id"], account_id);
        assert_eq!(order["paymentAccount"]["name"], expected_name);
        assert_eq!(order["paymentAccount"]["accountType"], expected_type);
        let order_id = order["id"].as_str().expect("order id");
        let stored: Option<String> = sqlx::query_scalar(
            "SELECT payment_account_id::text FROM orders WHERE id = $1::uuid AND store_id = $2::uuid",
        )
        .bind(order_id)
        .bind(&store_a)
        .fetch_one(pool.pool())
        .await
        .expect("row payment_account_id order");
        assert_eq!(stored.as_deref(), Some(account_id));

        let detail = auth_get(
            addr,
            &owner,
            &format!("/api/v1/stores/{store_a}/orders/{order_id}"),
        );
        assert_eq!(detail.status, 200);
        let detail = detail.json();
        assert_eq!(detail["paymentAccountId"], account_id);
        assert_eq!(detail["paymentAccount"]["accountType"], expected_type);
    }

    let list = auth_get(addr, &owner, &format!("/api/v1/stores/{store_a}/orders"));
    assert_eq!(list.status, 200);
    let list_body = list.json();
    let data = list_body["data"].as_array().expect("data order");
    assert_eq!(data.len(), 3);
    assert!(
        data.iter()
            .all(|order| order["paymentAccount"]["id"].is_string())
    );

    let orders_before = order_count(&pool, &store_a).await;
    let items_before = order_item_count(&pool, &store_a).await;
    let invalid_cases: Vec<(&str, Value, u16, &str)> = vec![
        (
            "missing paymentAccountId",
            order_payload(&product, 1, None),
            400,
            "VALIDATION_ERROR",
        ),
        (
            "invalid uuid",
            order_payload(&product, 1, Some("bukan-uuid")),
            400,
            "VALIDATION_ERROR",
        ),
        (
            "unknown account",
            order_payload(&product, 1, Some("123e4567-e89b-42d3-a456-426614174000")),
            404,
            "NOT_FOUND",
        ),
        (
            "cross-store account",
            order_payload(&product, 1, Some(&other_store_account)),
            404,
            "NOT_FOUND",
        ),
        (
            "inactive account",
            order_payload(&product, 1, Some(&inactive_id)),
            409,
            "CONFLICT",
        ),
        (
            "null paymentAccountId",
            {
                let mut payload = order_payload(&product, 1, None);
                payload["paymentAccountId"] = Value::Null;
                payload
            },
            400,
            "VALIDATION_ERROR",
        ),
    ];
    for (label, payload, expected_status, expected_code) in invalid_cases {
        let reply = create_order_http(addr, &owner, &store_a, &payload);
        assert_eq!(reply.status, expected_status, "{label}: {}", reply.body);
        assert_eq!(reply.error_code(), expected_code, "{label}");
    }

    let mut unknown_field = order_payload(&product, 1, Some(&bank_id));
    unknown_field["paymentMethod"] = json!("QRIS");
    let reply = create_order_http(addr, &owner, &store_a, &unknown_field);
    assert_eq!(reply.status, 400, "{}", reply.body);
    assert_eq!(reply.error_code(), "VALIDATION_ERROR");

    // Staff dan non-member tidak dapat membuat order.
    let staff_reply = create_order_http(
        addr,
        &staff,
        &store_a,
        &order_payload(&product, 1, Some(&bank_id)),
    );
    assert_eq!(staff_reply.status, 403, "{}", staff_reply.body);
    assert_eq!(staff_reply.error_code(), "FORBIDDEN");
    let outsider_reply = create_order_http(
        addr,
        &outsider,
        &store_a,
        &order_payload(&product, 1, Some(&bank_id)),
    );
    assert_eq!(outsider_reply.status, 404, "{}", outsider_reply.body);
    assert_eq!(outsider_reply.error_code(), "NOT_FOUND");

    assert_eq!(order_count(&pool, &store_a).await, orders_before);
    assert_eq!(order_item_count(&pool, &store_a).await, items_before);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_changes_account_only_before_payment_and_cash_movement() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let (_, owner) = register_and_login(addr, &owner_email).await;
    let (staff_id, staff) = register_and_login(addr, &staff_email).await;
    let store = create_store(addr, &owner, category, "Toko FIN-06 Ubah").await;
    let other_store = create_store(addr, &owner, category, "Toko FIN-06 Lain").await;
    seed_membership(&pool, &staff_id, &store, "staff").await;

    let cash_id = default_account(&pool, &store).await;
    let bank_id = create_account(addr, &owner, &store, "Bank", "bank").await;
    let ewallet_id = create_account(addr, &owner, &store, "E-Wallet", "ewallet").await;
    let inactive_id = create_account(addr, &owner, &store, "Nonaktif", "bank").await;
    sqlx::query("UPDATE financial_accounts SET is_active = false WHERE id = $1::uuid")
        .bind(&inactive_id)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan akun");
    let other_account = default_account(&pool, &other_store).await;
    let product = seed_product(&pool, &store, "FIN06-B", 50_000, 30).await;

    let order_id = create_order_ok(addr, &owner, &store, &product, &cash_id);

    // Owner mengganti akun order unpaid tanpa cash movement.
    let changed = patch_order_http(
        addr,
        &owner,
        &store,
        &order_id,
        &json!({ "paymentAccountId": bank_id }),
    );
    assert_eq!(changed.status, 200, "ganti ke bank: {}", changed.body);
    let changed = changed.json();
    assert_eq!(changed["paymentAccountId"], bank_id);
    assert_eq!(changed["paymentAccount"]["accountType"], "bank");

    // Penggantian ke akun inactive/lintas toko/invalid/null ditolak tanpa perubahan.
    for (payload, expected_status, expected_code) in [
        (json!({ "paymentAccountId": inactive_id }), 409, "CONFLICT"),
        (
            json!({ "paymentAccountId": other_account }),
            404,
            "NOT_FOUND",
        ),
        (
            json!({ "paymentAccountId": "bukan-uuid" }),
            400,
            "VALIDATION_ERROR",
        ),
        (
            json!({ "paymentAccountId": Value::Null }),
            400,
            "VALIDATION_ERROR",
        ),
    ] {
        let reply = patch_order_http(addr, &owner, &store, &order_id, &payload);
        assert_eq!(reply.status, expected_status, "body={}", reply.body);
        assert_eq!(reply.error_code(), expected_code);
    }
    let stored: String =
        sqlx::query_scalar("SELECT payment_account_id::text FROM orders WHERE id = $1::uuid")
            .bind(&order_id)
            .fetch_one(pool.pool())
            .await
            .expect("akun tersimpan");
    assert_eq!(stored, bank_id);

    // Staff tetap tidak boleh update order.
    let staff_reply = patch_order_http(
        addr,
        &staff,
        &store,
        &order_id,
        &json!({ "paymentAccountId": ewallet_id }),
    );
    assert_eq!(staff_reply.status, 403, "{}", staff_reply.body);
    assert_eq!(staff_reply.error_code(), "FORBIDDEN");

    // Order unpaid yang sudah paid tidak dapat mengganti akun meski belum ada movement.
    let paid = patch_order_http(
        addr,
        &owner,
        &store,
        &order_id,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(paid.status, 200, "{}", paid.body);
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store).await,
        0
    );
    let after_paid = patch_order_http(
        addr,
        &owner,
        &store,
        &order_id,
        &json!({ "paymentAccountId": ewallet_id }),
    );
    assert_eq!(after_paid.status, 409, "{}", after_paid.body);
    assert_eq!(after_paid.error_code(), "CONFLICT");

    // Setelah movement tercatat, akun juga tidak dapat diganti.
    advance_to_shipped(addr, &owner, &store, &order_id);
    let completed = advance_status(addr, &owner, &store, &order_id, "completed");
    assert_eq!(completed.status, 200, "{}", completed.body);
    let inflow = inflow_accounts(&pool, &order_id).await;
    assert_eq!(inflow.len(), 1);
    assert_eq!(inflow[0].0, bank_id);
    let after_movement = patch_order_http(
        addr,
        &owner,
        &store,
        &order_id,
        &json!({ "paymentAccountId": ewallet_id }),
    );
    assert_eq!(after_movement.status, 409, "{}", after_movement.body);
    assert_eq!(after_movement.error_code(), "CONFLICT");

    // Request yang mengubah akun + paid sekaligus memakai akun baru yang tersimpan.
    let combined_order = create_order_ok(addr, &owner, &store, &product, &cash_id);
    let combined = patch_order_http(
        addr,
        &owner,
        &store,
        &combined_order,
        &json!({ "paymentAccountId": ewallet_id, "paymentStatus": "paid" }),
    );
    assert_eq!(combined.status, 200, "{}", combined.body);
    let combined_json = combined.json();
    assert_eq!(combined_json["paymentAccountId"], ewallet_id);
    assert_eq!(combined_json["paymentStatus"], "paid");
    advance_to_shipped(addr, &owner, &store, &combined_order);
    let combined_complete = advance_status(addr, &owner, &store, &combined_order, "completed");
    assert_eq!(combined_complete.status, 200, "{}", combined_complete.body);
    let combined_inflow = inflow_accounts(&pool, &combined_order).await;
    assert_eq!(combined_inflow.len(), 1);
    assert_eq!(combined_inflow[0].0, ewallet_id);

    cleanup_store(&pool, &store).await;
    cleanup_store(&pool, &other_store).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn order_inflows_use_selected_account_and_historical_fallback() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (_, owner) = register_and_login(addr, &owner_email).await;
    let store = create_store(addr, &owner, category, "Toko FIN-06 Inflow").await;
    let cash_id = default_account(&pool, &store).await;
    let bank_id = create_account(addr, &owner, &store, "Bank", "bank").await;
    let ewallet_id = create_account(addr, &owner, &store, "E-Wallet", "ewallet").await;
    let product = seed_product(&pool, &store, "FIN06-C", 100_000, 50).await;

    // 1) Paid sebelum completion → completion membuat income + inflow ke akun bank.
    let bank_order = create_order_ok(addr, &owner, &store, &product, &bank_id);
    let paid = patch_order_http(
        addr,
        &owner,
        &store,
        &bank_order,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(paid.status, 200, "{}", paid.body);
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store).await,
        0
    );
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store).await,
        0
    );
    advance_to_shipped(addr, &owner, &store, &bank_order);
    let completed = advance_status(addr, &owner, &store, &bank_order, "completed");
    assert_eq!(completed.status, 200, "{}", completed.body);
    let inflows = inflow_accounts(&pool, &bank_order).await;
    assert_eq!(inflows.len(), 1);
    assert_eq!(inflows[0].0, bank_id);
    assert_eq!(inflows[0].1, 200_000);
    assert_eq!(
        inflows[0].2.as_deref(),
        Some(format!("order:{bank_order}:completion:inflow").as_str())
    );
    let income = order_income_summary(&pool, &bank_order).await;
    assert_eq!(
        income,
        (200_000, "income".to_owned(), "order_completion".to_owned())
    );

    // 2) Completed saat unpaid → hanya income; pembayaran kemudian memakai e-wallet.
    let ewallet_order = create_order_ok(addr, &owner, &store, &product, &ewallet_id);
    advance_to_shipped(addr, &owner, &store, &ewallet_order);
    let completed_unpaid = advance_status(addr, &owner, &store, &ewallet_order, "completed");
    assert_eq!(completed_unpaid.status, 200, "{}", completed_unpaid.body);
    assert_eq!(inflow_accounts(&pool, &ewallet_order).await.len(), 0);
    assert_eq!(order_income_summary(&pool, &ewallet_order).await.0, 200_000);
    let paid_later = patch_order_http(
        addr,
        &owner,
        &store,
        &ewallet_order,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(paid_later.status, 200, "{}", paid_later.body);
    let inflows = inflow_accounts(&pool, &ewallet_order).await;
    assert_eq!(inflows.len(), 1);
    assert_eq!(inflows[0].0, ewallet_id);
    assert_eq!(inflows[0].1, 200_000);

    // 3) Unpaid belum completed: paid tidak membuat inflow prematur; completion
    //    kemudian memakai akun pilihan order.
    let early_order = create_order_ok(addr, &owner, &store, &product, &cash_id);
    let early_paid = patch_order_http(
        addr,
        &owner,
        &store,
        &early_order,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(early_paid.status, 200, "{}", early_paid.body);
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store).await,
        2
    );
    assert_eq!(inflow_accounts(&pool, &early_order).await.len(), 0);
    advance_to_shipped(addr, &owner, &store, &early_order);
    let early_complete = advance_status(addr, &owner, &store, &early_order, "completed");
    assert_eq!(early_complete.status, 200, "{}", early_complete.body);
    let inflows = inflow_accounts(&pool, &early_order).await;
    assert_eq!(inflows.len(), 1);
    assert_eq!(inflows[0].0, cash_id);

    // 4) Row historis dengan payment_account_id NULL memakai fallback default aktif.
    let historical_order = create_order_ok(addr, &owner, &store, &product, &ewallet_id);
    sqlx::query("UPDATE orders SET payment_account_id = NULL WHERE id = $1::uuid")
        .bind(&historical_order)
        .execute(pool.pool())
        .await
        .expect("simulasikan order historis tanpa akun");
    let detail = auth_get(
        addr,
        &owner,
        &format!("/api/v1/stores/{store}/orders/{historical_order}"),
    );
    assert_eq!(detail.status, 200);
    assert!(detail.json()["paymentAccountId"].is_null());
    assert!(detail.json()["paymentAccount"].is_null());
    let historical_paid = patch_order_http(
        addr,
        &owner,
        &store,
        &historical_order,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(historical_paid.status, 200, "{}", historical_paid.body);
    advance_to_shipped(addr, &owner, &store, &historical_order);
    let historical_complete = advance_status(addr, &owner, &store, &historical_order, "completed");
    assert_eq!(
        historical_complete.status, 200,
        "{}",
        historical_complete.body
    );
    let inflows = inflow_accounts(&pool, &historical_order).await;
    assert_eq!(inflows.len(), 1);
    assert_eq!(inflows[0].0, cash_id);

    // Revenue total tetap satu income per order; jumlah transaksi = 4 order.
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store).await,
        4
    );
    assert_eq!(
        count_for_store(&pool, "financial_cash_movements", &store).await,
        4
    );

    cleanup_store(&pool, &store).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn account_change_and_payment_serialize_and_failed_movement_rolls_back() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (owner_id, owner) = register_and_login(addr, &owner_email).await;
    let store = create_store(addr, &owner, category, "Toko FIN-06 Race").await;
    let cash_id = default_account(&pool, &store).await;
    let bank_id = create_account(addr, &owner, &store, "Bank", "bank").await;
    let product = seed_product(&pool, &store, "FIN06-D", 40_000, 20).await;

    // Siapkan order completed unpaid tanpa movement.
    let order_id = create_order_ok(addr, &owner, &store, &product, &cash_id);
    advance_to_shipped(addr, &owner, &store, &order_id);
    let completed = advance_status(addr, &owner, &store, &order_id, "completed");
    assert_eq!(completed.status, 200, "{}", completed.body);
    assert_eq!(inflow_accounts(&pool, &order_id).await.len(), 0);

    let barrier = Arc::new(Barrier::new(2));
    let change_token = owner.clone();
    let pay_token = owner.clone();
    let change_store = store.clone();
    let pay_store = store.clone();
    let change_order = order_id.clone();
    let pay_order = order_id.clone();
    let change_barrier = Arc::clone(&barrier);
    let pay_barrier = Arc::clone(&barrier);
    let change_bank_id = bank_id.clone();
    let change_handle = thread::spawn(move || {
        change_barrier.wait();
        patch_order_http(
            addr,
            &change_token,
            &change_store,
            &change_order,
            &json!({ "paymentAccountId": change_bank_id }),
        )
    });
    let pay_handle = thread::spawn(move || {
        pay_barrier.wait();
        patch_order_http(
            addr,
            &pay_token,
            &pay_store,
            &pay_order,
            &json!({ "paymentStatus": "paid" }),
        )
    });
    let change_reply = change_handle.join().expect("thread ganti akun");
    let pay_reply = pay_handle.join().expect("thread bayar");
    assert_eq!(pay_reply.status, 200, "bayar: {}", pay_reply.body);
    assert!(
        matches!(change_reply.status, 200 | 409),
        "ganti akun: status={} body={}",
        change_reply.status,
        change_reply.body
    );
    let inflow = inflow_accounts(&pool, &order_id).await;
    assert_eq!(inflow.len(), 1);
    let stored_account: String =
        sqlx::query_scalar("SELECT payment_account_id::text FROM orders WHERE id = $1::uuid")
            .bind(&order_id)
            .fetch_one(pool.pool())
            .await
            .expect("akun order setelah race");
    if change_reply.status == 200 {
        assert_eq!(stored_account, bank_id);
        assert_eq!(inflow[0].0, bank_id);
    } else {
        assert_eq!(change_reply.error_code(), "CONFLICT");
        assert_eq!(stored_account, cash_id);
        assert_eq!(inflow[0].0, cash_id);
    }
    assert_eq!(
        count_for_store(&pool, "financial_transactions", &store).await,
        1
    );

    // Kegagalan insert cash movement (idempotency key konflik) me-rollback completion.
    let rollback_order = create_order_ok(addr, &owner, &store, &product, &bank_id);
    advance_to_shipped(addr, &owner, &store, &rollback_order);
    let paid = patch_order_http(
        addr,
        &owner,
        &store,
        &rollback_order,
        &json!({ "paymentStatus": "paid" }),
    );
    assert_eq!(paid.status, 200, "{}", paid.body);

    let conflict_tx: String = sqlx::query_scalar(
        "INSERT INTO financial_transactions \
            (store_id, category_id, created_by, transaction_type, source_type, amount, occurred_at) \
         SELECT $1::uuid, fc.id, $2::uuid, 'income', 'manual', 5000, now() \
         FROM financial_categories fc \
         WHERE fc.store_id = $1::uuid AND fc.is_default = true \
         RETURNING id::text",
    )
    .bind(&store)
    .bind(&owner_id)
    .fetch_one(pool.pool())
    .await
    .expect("transaksi manual konflik");
    sqlx::query(
        "INSERT INTO financial_cash_movements \
            (store_id, transaction_id, account_id, created_by, direction, amount, occurred_at, idempotency_key) \
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'inflow', 5000, now(), $5)",
    )
    .bind(&store)
    .bind(&conflict_tx)
    .bind(&bank_id)
    .bind(&owner_id)
    .bind(format!("order:{rollback_order}:completion:inflow"))
    .execute(pool.pool())
    .await
    .expect("insert movement konflik");

    let failed = advance_status(addr, &owner, &store, &rollback_order, "completed");
    assert_eq!(failed.status, 409, "{}", failed.body);
    assert_eq!(failed.error_code(), "CONFLICT");
    let state: (String, String) =
        sqlx::query_as("SELECT status, payment_status FROM orders WHERE id = $1::uuid")
            .bind(&rollback_order)
            .fetch_one(pool.pool())
            .await
            .expect("state order setelah rollback");
    assert_eq!(state, ("shipped".to_owned(), "paid".to_owned()));
    let order_tx_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM financial_transactions WHERE order_id = $1::uuid")
            .bind(&rollback_order)
            .fetch_one(pool.pool())
            .await
            .expect("hitung transaksi order rollback");
    assert_eq!(order_tx_count, 0);

    cleanup_store(&pool, &store).await;
    cleanup_users(&pool, &prefix).await;
}
