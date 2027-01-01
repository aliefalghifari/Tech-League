//! Integration test FIN-04 melalui router Axum aktif dan PostgreSQL nyata:
//! daftar/detail transaksi, input manual, void/reversal, koreksi harga order,
//! histori/cash adjustment, otorisasi owner/staff, tenant isolation, serta
//! perilaku rollback dan konkurensi.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0012`.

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
    format!("fin04-{tag}-{}-{nanos}-{counter}", std::process::id())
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
        .set_read_timeout(Some(Duration::from_secs(20)))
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

fn auth_get(addr: SocketAddr, token: &str, path: &str) -> Reply {
    let auth = bearer(token);
    request(addr, "GET", path, &[("Authorization", &auth)], None)
}

fn auth_post(addr: SocketAddr, token: &str, path: &str, body: &Value) -> Reply {
    let auth = bearer(token);
    request(addr, "POST", path, &[("Authorization", &auth)], Some(body))
}

fn auth_patch(addr: SocketAddr, token: &str, path: &str, body: &Value) -> Reply {
    let auth = bearer(token);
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

fn register_with_timezone(addr: SocketAddr, full_name: &str, email: &str, timezone: &str) -> Reply {
    request(
        addr,
        "POST",
        "/api/v1/auth/register",
        &[],
        Some(&json!({
            "fullName": full_name,
            "email": email,
            "password": PASSWORD,
            "timezone": timezone,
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

async fn setup(rate_limit_max: usize) -> Option<(TestServer, Arc<SqlxPool>, String)> {
    let (database_url, cert_path) =
        common::optional_test_database_tls("fin04_financial_transactions")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin04_financial_transactions",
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
         WHERE version = '0012_financial_transaction_corrections.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0012");
    assert!(
        migration_applied.is_some(),
        "migrasi 0012 belum diterapkan; jalankan `cargo run --bin migrate` pada database test"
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

async fn create_store_via_api(
    addr: SocketAddr,
    token: &str,
    name: &str,
    category_id: i16,
) -> String {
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

async fn seed_category(
    pool: &SqlxPool,
    store_id: &str,
    name: &str,
    transaction_type: &str,
    expense_type: Option<&str>,
    is_active: bool,
) -> String {
    sqlx::query_scalar(
        "INSERT INTO financial_categories \
            (store_id, name, transaction_type, expense_type, is_system, is_active) \
         VALUES ($1::uuid, $2, $3, $4, false, $5) RETURNING id::text",
    )
    .bind(store_id)
    .bind(name)
    .bind(transaction_type)
    .bind(expense_type)
    .bind(is_active)
    .fetch_one(pool.pool())
    .await
    .expect("seed kategori finansial uji")
}

async fn seed_account(
    pool: &SqlxPool,
    store_id: &str,
    name: &str,
    account_type: &str,
    is_active: bool,
) -> String {
    sqlx::query_scalar(
        "INSERT INTO financial_accounts \
            (store_id, name, account_type, opening_balance, is_active) \
         VALUES ($1::uuid, $2, $3, 0, $4) RETURNING id::text",
    )
    .bind(store_id)
    .bind(name)
    .bind(account_type)
    .bind(is_active)
    .fetch_one(pool.pool())
    .await
    .expect("seed akun finansial uji")
}

async fn default_income_category(pool: &SqlxPool, store_id: &str) -> String {
    sqlx::query_scalar(
        "SELECT id::text FROM financial_categories \
         WHERE store_id = $1::uuid AND transaction_type = 'income' AND is_default = true",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("kategori income default toko")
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

fn manual_payload(
    transaction_type: &str,
    expense_type: Option<&str>,
    category_id: &str,
    amount: i64,
    description: &str,
    occurred_at: &str,
    account_id: &str,
) -> Value {
    let mut body = json!({
        "transactionType": transaction_type,
        "categoryId": category_id,
        "amount": amount,
        "description": description,
        "occurredAt": occurred_at,
        "accountId": account_id,
    });
    if let Some(expense_type) = expense_type {
        body["expenseType"] = json!(expense_type);
    }
    body
}

async fn create_manual_ok(addr: SocketAddr, token: &str, store_id: &str, payload: &Value) -> Value {
    let reply = auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/financial-transactions"),
        payload,
    );
    assert_eq!(reply.status, 201, "create manual: body={}", reply.body);
    reply.json()
}

async fn cleanup_store(pool: &SqlxPool, store_id: &str) {
    for statement in [
        "DELETE FROM fixed_expense_reminders WHERE store_id = $1::uuid",
        "DELETE FROM fixed_expense_templates WHERE store_id = $1::uuid",
        "DELETE FROM order_financial_cash_adjustments WHERE store_id = $1::uuid",
        "DELETE FROM order_financial_correction_items WHERE store_id = $1::uuid",
        "DELETE FROM order_financial_corrections WHERE store_id = $1::uuid",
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

fn order_payload(items: &[(&str, i64)], payment_account_id: &str) -> Value {
    json!({
        "customerName": "Pelanggan Uji",
        "customerPhone": "08123456789",
        "customerAddress": "Jl. Uji 1",
        "paymentAccountId": payment_account_id,
        "items": items
            .iter()
            .map(|(product_id, quantity)| json!({
                "productId": product_id,
                "quantity": quantity,
            }))
            .collect::<Vec<_>>(),
    })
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

fn advance_order_to_completed(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    order_id: &str,
    paid: bool,
) -> Value {
    let mut first = json!({ "status": "waiting_qc" });
    if paid {
        first["paymentStatus"] = json!("paid");
    }
    let reply = patch_order_http(addr, token, store_id, order_id, &first);
    assert_eq!(reply.status, 200, "order waiting_qc: body={}", reply.body);
    for status in ["processing", "shipped", "completed"] {
        let reply = patch_order_http(
            addr,
            token,
            store_id,
            order_id,
            &json!({ "status": status }),
        );
        assert_eq!(reply.status, 200, "order {status}: body={}", reply.body);
    }
    let reply = auth_get(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
    );
    assert_eq!(reply.status, 200, "order detail: body={}", reply.body);
    reply.json()
}

fn correction_payload(
    reason: &str,
    expected_updated_at: &str,
    items: &[(&str, i64)],
    cash_adjustment: Option<(i64, &str, &str)>,
) -> Value {
    let mut body = json!({
        "reason": reason,
        "expectedUpdatedAt": expected_updated_at,
        "items": items
            .iter()
            .map(|(order_item_id, unit_price)| json!({
                "orderItemId": order_item_id,
                "unitPrice": unit_price,
            }))
            .collect::<Vec<_>>(),
    });
    if let Some((amount, account_id, occurred_at)) = cash_adjustment {
        body["cashAdjustment"] = json!({
            "amount": amount,
            "accountId": account_id,
            "occurredAt": occurred_at,
        });
    }
    body
}

async fn count_rows(pool: &SqlxPool, table: &str, store_id: &str) -> i64 {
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

async fn transaction_status(
    pool: &SqlxPool,
    transaction_id: &str,
) -> (String, Option<String>, Option<String>, Option<String>) {
    sqlx::query_as(
        "SELECT status, voided_at::text, voided_by::text, void_reason \
         FROM financial_transactions WHERE id = $1::uuid",
    )
    .bind(transaction_id)
    .fetch_one(pool.pool())
    .await
    .expect("baca status transaksi")
}

fn spawn_void_request(
    addr: SocketAddr,
    token: String,
    store_id: String,
    transaction_id: String,
    reason: String,
    barrier: Arc<Barrier>,
) -> thread::JoinHandle<(u16, String)> {
    thread::spawn(move || {
        barrier.wait();
        let reply = auth_post(
            addr,
            &token,
            &format!("/api/v1/stores/{store_id}/financial-transactions/{transaction_id}/void"),
            &json!({ "reason": reason }),
        );
        (reply.status, reply.body)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transactions_list_detail_manual_validation_and_authorization() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;

    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let outsider_email = format!("{prefix}-outsider@example.com");
    let owner_b_email = format!("{prefix}-owner-b@example.com");
    assert_eq!(
        register_with_timezone(server.addr, "Owner A", &owner_email, "Asia/Jakarta").status,
        201
    );
    assert_eq!(register(server.addr, "Staff A", &staff_email).status, 201);
    assert_eq!(
        register(server.addr, "Outsider", &outsider_email).status,
        201
    );
    assert_eq!(register(server.addr, "Owner B", &owner_b_email).status, 201);
    let owner = login(server.addr, &owner_email);
    let staff = login(server.addr, &staff_email);
    let outsider = login(server.addr, &outsider_email);
    let owner_b = login(server.addr, &owner_b_email);

    let store_a =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko A"), category).await;
    let store_b =
        create_store_via_api(server.addr, &owner_b, &format!("{prefix} Toko B"), category).await;
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_a, "staff").await;

    let income_category = default_income_category(&pool, &store_a).await;
    let account = default_account(&pool, &store_a).await;
    let variable_category = seed_category(
        &pool,
        &store_a,
        "Operasional",
        "expense",
        Some("variable"),
        true,
    )
    .await;
    let fixed_category =
        seed_category(&pool, &store_a, "Sewa", "expense", Some("fixed"), true).await;
    let inactive_category =
        seed_category(&pool, &store_a, "Lama", "expense", Some("variable"), false).await;
    let inactive_account = seed_account(&pool, &store_a, "Akun Nonaktif", "bank", false).await;
    let other_store_account = default_account(&pool, &store_b).await;

    // Staff boleh mencatat income manual dan expense variable.
    let income_created = create_manual_ok(
        server.addr,
        &staff,
        &store_a,
        &manual_payload(
            "income",
            None,
            &income_category,
            150_000,
            "  Penjualan manual  ",
            "2026-12-30T17:30:00Z",
            &account,
        ),
    )
    .await;
    assert_eq!(income_created["transaction"]["transactionType"], "income");
    assert_eq!(income_created["transaction"]["sourceType"], "manual");
    assert_eq!(income_created["transaction"]["expenseType"], Value::Null);
    assert_eq!(income_created["transaction"]["orderId"], Value::Null);
    assert_eq!(income_created["transaction"]["status"], "posted");
    assert_eq!(income_created["transaction"]["amount"], 150_000);
    assert_eq!(
        income_created["transaction"]["description"],
        "Penjualan manual"
    );
    assert_eq!(income_created["transaction"]["voidedAt"], Value::Null);
    assert_eq!(income_created["transaction"]["voidedBy"], Value::Null);
    assert_eq!(income_created["transaction"]["voidReason"], Value::Null);
    assert_eq!(income_created["cashMovement"]["direction"], "inflow");
    assert_eq!(income_created["cashMovement"]["amount"], 150_000);
    assert_eq!(income_created["cashMovement"]["accountId"], account);
    assert_eq!(
        income_created["cashMovement"]["transactionId"],
        income_created["transaction"]["id"]
    );
    let income_id = income_created["transaction"]["id"]
        .as_str()
        .expect("income id")
        .to_owned();

    let expense_created = create_manual_ok(
        server.addr,
        &owner,
        &store_a,
        &manual_payload(
            "expense",
            Some("variable"),
            &variable_category,
            45_000,
            "Biaya operasional",
            "2026-12-30T16:59:59Z",
            &account,
        ),
    )
    .await;
    assert_eq!(expense_created["transaction"]["transactionType"], "expense");
    assert_eq!(expense_created["transaction"]["expenseType"], "variable");
    assert_eq!(expense_created["cashMovement"]["direction"], "outflow");
    let expense_id = expense_created["transaction"]["id"]
        .as_str()
        .expect("expense id")
        .to_owned();

    let before_invalid_tx = count_rows(&pool, "financial_transactions", &store_a).await;
    let before_invalid_mv = count_rows(&pool, "financial_cash_movements", &store_a).await;

    // Fixed expense manual, income dengan expenseType, nominal/tanggal/deskripsi,
    // kategori/akun nonaktif atau lintas toko ditolak tanpa row parsial.
    let fixed_manual = manual_payload(
        "expense",
        Some("fixed"),
        &fixed_category,
        10_000,
        "Sewa manual",
        "2026-12-30T10:00:00Z",
        &account,
    );
    let invalid_cases = vec![
        (fixed_manual, "expenseType"),
        (
            manual_payload(
                "income",
                Some("variable"),
                &income_category,
                10_000,
                "Income salah tipe",
                "2026-12-30T10:00:00Z",
                &account,
            ),
            "expenseType",
        ),
        (
            manual_payload(
                "income",
                None,
                &income_category,
                0,
                "Nominal nol",
                "2026-12-30T10:00:00Z",
                &account,
            ),
            "amount",
        ),
        (
            manual_payload(
                "income",
                None,
                &income_category,
                10_000,
                "   ",
                "2026-12-30T10:00:00Z",
                &account,
            ),
            "description",
        ),
        (
            manual_payload(
                "income",
                None,
                &income_category,
                10_000,
                "Tanggal salah",
                "2026-02-30T10:00:00Z",
                &account,
            ),
            "occurredAt",
        ),
        (
            manual_payload(
                "expense",
                Some("variable"),
                &inactive_category,
                10_000,
                "Kategori nonaktif",
                "2026-12-30T10:00:00Z",
                &account,
            ),
            "categoryId",
        ),
        (
            manual_payload(
                "expense",
                Some("variable"),
                &fixed_category,
                10_000,
                "Kategori fixed",
                "2026-12-30T10:00:00Z",
                &account,
            ),
            "categoryId",
        ),
        (
            manual_payload(
                "income",
                None,
                &income_category,
                10_000,
                "Kategori lintas toko",
                "2026-12-30T10:00:00Z",
                &other_store_account,
            ),
            "accountId",
        ),
        (
            manual_payload(
                "expense",
                Some("variable"),
                &variable_category,
                10_000,
                "Akun nonaktif",
                "2026-12-30T10:00:00Z",
                &inactive_account,
            ),
            "accountId",
        ),
    ];
    for (payload, expected_field) in invalid_cases {
        let reply = auth_post(
            server.addr,
            &owner,
            &format!("/api/v1/stores/{store_a}/financial-transactions"),
            &payload,
        );
        assert_eq!(reply.status, 400, "payload={payload} body={}", reply.body);
        let json = reply.json();
        assert_eq!(json["error"]["code"], "VALIDATION_ERROR");
        assert!(
            json["error"]["fields"][expected_field].is_string(),
            "field {expected_field} harus dilaporkan: {}",
            reply.body
        );
    }
    assert_eq!(
        count_rows(&pool, "financial_transactions", &store_a).await,
        before_invalid_tx,
        "input invalid tidak boleh membuat transaksi parsial"
    );
    assert_eq!(
        count_rows(&pool, "financial_cash_movements", &store_a).await,
        before_invalid_mv,
        "input invalid tidak boleh membuat cash movement parsial"
    );

    // Body dengan field asing ditolak, termasuk upaya memanipulasi storeId.
    let mut foreign = manual_payload(
        "income",
        None,
        &income_category,
        10_000,
        "Field asing",
        "2026-12-30T10:00:00Z",
        &account,
    );
    foreign["storeId"] = json!(store_b);
    let foreign_reply = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/financial-transactions"),
        &foreign,
    );
    assert_eq!(foreign_reply.status, 400, "body={}", foreign_reply.body);

    // List owner/staff menampilkan data toko, terurut occurred_at DESC.
    for token in [&owner, &staff] {
        let list = auth_get(
            server.addr,
            token,
            &format!("/api/v1/stores/{store_a}/financial-transactions"),
        );
        assert_eq!(list.status, 200, "body={}", list.body);
        let json = list.json();
        assert_eq!(json["meta"]["total"], 2);
        assert_eq!(json["meta"]["page"], 1);
        assert_eq!(json["meta"]["limit"], 20);
        assert_eq!(json["data"][0]["id"], income_id);
        assert_eq!(json["data"][1]["id"], expense_id);
    }

    // Filter tipe/klasifikasi/status, tanggal inklusif berdasarkan timezone
    // pengguna (17:30Z = 31 Des 2026 di Asia/Jakarta), dan pagination.
    let only_income = auth_get(
        server.addr,
        &owner,
        &format!(
            "/api/v1/stores/{store_a}/financial-transactions?transactionType=income&status=posted"
        ),
    );
    assert_eq!(only_income.status, 200, "body={}", only_income.body);
    assert_eq!(only_income.json()["meta"]["total"], 1);
    assert_eq!(only_income.json()["data"][0]["id"], income_id);

    let only_variable = auth_get(
        server.addr,
        &owner,
        &format!(
            "/api/v1/stores/{store_a}/financial-transactions?transactionType=expense&expenseType=variable"
        ),
    );
    assert_eq!(only_variable.status, 200, "body={}", only_variable.body);
    assert_eq!(only_variable.json()["meta"]["total"], 1);
    assert_eq!(only_variable.json()["data"][0]["id"], expense_id);

    let date_filtered = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/financial-transactions?from=2026-12-31&to=2026-12-31"),
    );
    assert_eq!(date_filtered.status, 200, "body={}", date_filtered.body);
    assert_eq!(date_filtered.json()["meta"]["total"], 1);
    assert_eq!(date_filtered.json()["data"][0]["id"], income_id);

    let paged = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/financial-transactions?page=2&limit=1"),
    );
    assert_eq!(paged.status, 200, "body={}", paged.body);
    let paged_json = paged.json();
    assert_eq!(paged_json["meta"]["page"], 2);
    assert_eq!(paged_json["meta"]["limit"], 1);
    assert_eq!(paged_json["meta"]["total"], 2);
    assert_eq!(paged_json["data"][0]["id"], expense_id);

    for query in [
        "transactionType=lain",
        "expenseType=fixed?status=posted",
        "status=draft",
        "from=2026-12-31&to=2026-12-01",
        "from=2026-13-01",
        "to=2026-02-30",
        "page=0",
        "limit=101",
        "page=abc",
    ] {
        let reply = auth_get(
            server.addr,
            &owner,
            &format!("/api/v1/stores/{store_a}/financial-transactions?{query}"),
        );
        assert_eq!(reply.status, 400, "query={query} body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "VALIDATION_ERROR");
    }

    // Detail memuat transaction dan seluruh cash movement.
    let detail = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_a}/financial-transactions/{income_id}"),
    );
    assert_eq!(detail.status, 200, "body={}", detail.body);
    let detail_json = detail.json();
    assert_eq!(detail_json["transaction"]["id"], income_id);
    assert_eq!(
        detail_json["cashMovements"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(detail_json["cashMovements"][0]["direction"], "inflow");

    // Tenant isolation, resource tidak ada, UUID invalid, dan tanpa token.
    let cross_detail = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/financial-transactions/{income_id}"),
    );
    assert_eq!(cross_detail.status, 200);
    let owner_b_detail = auth_get(
        server.addr,
        &owner_b,
        &format!("/api/v1/stores/{store_b}/financial-transactions/{income_id}"),
    );
    assert_eq!(owner_b_detail.status, 404, "body={}", owner_b_detail.body);
    assert_eq!(owner_b_detail.json()["error"]["code"], "NOT_FOUND");
    let outsider_list = auth_get(
        server.addr,
        &outsider,
        &format!("/api/v1/stores/{store_a}/financial-transactions"),
    );
    assert_eq!(outsider_list.status, 404, "body={}", outsider_list.body);
    let outsider_create = auth_post(
        server.addr,
        &outsider,
        &format!("/api/v1/stores/{store_a}/financial-transactions"),
        &manual_payload(
            "income",
            None,
            &income_category,
            10_000,
            "Bukan anggota",
            "2026-12-30T10:00:00Z",
            &account,
        ),
    );
    assert_eq!(outsider_create.status, 404, "body={}", outsider_create.body);

    let invalid_tx_uuid = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/financial-transactions/bukan-uuid"),
    );
    assert_eq!(invalid_tx_uuid.status, 400, "body={}", invalid_tx_uuid.body);
    let invalid_store_uuid = auth_get(
        server.addr,
        &owner,
        "/api/v1/stores/bukan-uuid/financial-transactions",
    );
    assert_eq!(invalid_store_uuid.status, 400);
    let anonymous = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/financial-transactions"),
        &[],
        None,
    );
    assert_eq!(anonymous.status, 401, "body={}", anonymous.body);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn void_reversal_manual_fixed_partial_and_concurrency() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    assert_eq!(register(server.addr, "Owner", &owner_email).status, 201);
    assert_eq!(register(server.addr, "Staff", &staff_email).status, 201);
    let owner = login(server.addr, &owner_email);
    let staff = login(server.addr, &staff_email);
    let store_id =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko"), category).await;
    let owner_id = user_id(&pool, &owner_email).await;
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;

    let income_category = default_income_category(&pool, &store_id).await;
    let variable_category = seed_category(
        &pool,
        &store_id,
        "Operasional",
        "expense",
        Some("variable"),
        true,
    )
    .await;
    let fixed_category =
        seed_category(&pool, &store_id, "Sewa", "expense", Some("fixed"), true).await;
    let account = default_account(&pool, &store_id).await;

    // Staff tidak boleh void/reversal (403).
    let manual_income = create_manual_ok(
        server.addr,
        &owner,
        &store_id,
        &manual_payload(
            "income",
            None,
            &income_category,
            100_000,
            "Income untuk void",
            "2026-12-30T10:00:00Z",
            &account,
        ),
    )
    .await;
    let income_id = manual_income["transaction"]["id"]
        .as_str()
        .expect("income id")
        .to_owned();
    let staff_void = auth_post(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{income_id}/void"),
        &json!({ "reason": "Salah nominal" }),
    );
    assert_eq!(staff_void.status, 403, "body={}", staff_void.body);
    assert_eq!(staff_void.json()["error"]["code"], "FORBIDDEN");

    // Owner void income manual -> reversal outflow, metadata void tersimpan.
    let voided = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{income_id}/void"),
        &json!({ "reason": "  Salah nominal  " }),
    );
    assert_eq!(voided.status, 200, "body={}", voided.body);
    let voided_json = voided.json();
    assert_eq!(voided_json["transaction"]["status"], "void");
    assert_eq!(voided_json["transaction"]["voidReason"], "Salah nominal");
    assert_eq!(voided_json["transaction"]["voidedBy"], owner_id);
    assert!(voided_json["transaction"]["voidedAt"].is_string());
    assert_eq!(
        voided_json["reversalMovements"].as_array().map(Vec::len),
        Some(1)
    );
    let reversal = &voided_json["reversalMovements"][0];
    assert_eq!(reversal["direction"], "outflow");
    assert_eq!(reversal["amount"], 100_000);
    assert_eq!(reversal["accountId"], account);
    assert_eq!(reversal["createdBy"], owner_id);
    assert!(reversal["reversalOfId"].is_string());

    // Detail tetap menampilkan movement asal dan reversal.
    let detail = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{income_id}"),
    );
    assert_eq!(detail.status, 200, "body={}", detail.body);
    let movements = detail.json()["cashMovements"]
        .as_array()
        .expect("cashMovements")
        .clone();
    assert_eq!(movements.len(), 2);
    assert!(movements.iter().any(|m| m["direction"] == "inflow"));
    assert!(movements.iter().any(|m| m["direction"] == "outflow"));

    // Void kedua -> 409 tanpa movement tambahan.
    let movements_before = count_rows(&pool, "financial_cash_movements", &store_id).await;
    let duplicate = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{income_id}/void"),
        &json!({ "reason": "Ulangi" }),
    );
    assert_eq!(duplicate.status, 409, "body={}", duplicate.body);
    assert_eq!(duplicate.json()["error"]["code"], "CONFLICT");
    assert_eq!(
        count_rows(&pool, "financial_cash_movements", &store_id).await,
        movements_before
    );

    // Void expense -> reversal inflow.
    let expense = create_manual_ok(
        server.addr,
        &owner,
        &store_id,
        &manual_payload(
            "expense",
            Some("variable"),
            &variable_category,
            25_000,
            "Biaya listrik",
            "2026-12-30T10:00:00Z",
            &account,
        ),
    )
    .await;
    let expense_id = expense["transaction"]["id"]
        .as_str()
        .expect("expense id")
        .to_owned();
    let void_expense = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{expense_id}/void"),
        &json!({ "reason": "Dobel input" }),
    );
    assert_eq!(void_expense.status, 200, "body={}", void_expense.body);
    assert_eq!(
        void_expense.json()["reversalMovements"][0]["direction"],
        "inflow"
    );

    // Alasan invalid / UUID invalid / body field asing -> 400.
    let tx_for_validation = create_manual_ok(
        server.addr,
        &owner,
        &store_id,
        &manual_payload(
            "income",
            None,
            &income_category,
            10_000,
            "Validasi void",
            "2026-12-30T10:00:00Z",
            &account,
        ),
    )
    .await;
    let validation_id = tx_for_validation["transaction"]["id"]
        .as_str()
        .expect("tx id")
        .to_owned();
    for body in [
        json!({ "reason": "   " }),
        json!({ "reason": "x".repeat(1001) }),
        json!({ "reason": "ok", "storeId": store_id }),
    ] {
        let reply = auth_post(
            server.addr,
            &owner,
            &format!("/api/v1/stores/{store_id}/financial-transactions/{validation_id}/void"),
            &body,
        );
        assert_eq!(reply.status, 400, "body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "VALIDATION_ERROR");
    }
    let bad_uuid = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/bukan-uuid/void"),
        &json!({ "reason": "Salah" }),
    );
    assert_eq!(bad_uuid.status, 400);

    // Transaksi tanpa movement dapat di-void tanpa membuat movement buatan.
    let no_movement_id: String = sqlx::query_scalar(
        "INSERT INTO financial_transactions \
            (store_id, category_id, created_by, transaction_type, source_type, \
             amount, description, occurred_at) \
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'income', 'manual', 5000, 'Tanpa movement', now()) \
         RETURNING id::text",
    )
    .bind(&store_id)
    .bind(&income_category)
    .bind(&owner_id)
    .fetch_one(pool.pool())
    .await
    .expect("seed transaksi tanpa movement");
    let no_movement_void = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{no_movement_id}/void"),
        &json!({ "reason": "Koreksi" }),
    );
    assert_eq!(
        no_movement_void.status, 200,
        "body={}",
        no_movement_void.body
    );
    assert_eq!(
        no_movement_void.json()["reversalMovements"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );

    // Beberapa movement asal + partial reversal: hanya movement belum
    // direversal yang dibuatkan reversal.
    let multi = create_manual_ok(
        server.addr,
        &owner,
        &store_id,
        &manual_payload(
            "income",
            None,
            &income_category,
            30_000,
            "Multi movement",
            "2026-12-30T11:00:00Z",
            &account,
        ),
    )
    .await;
    let multi_id = multi["transaction"]["id"]
        .as_str()
        .expect("multi tx id")
        .to_owned();
    let first_movement_id = multi["cashMovement"]["id"]
        .as_str()
        .expect("first movement id")
        .to_owned();
    let second_movement_id: String = sqlx::query_scalar(
        "INSERT INTO financial_cash_movements \
            (store_id, transaction_id, account_id, created_by, direction, amount, occurred_at) \
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'inflow', 30000, now()) \
         RETURNING id::text",
    )
    .bind(&store_id)
    .bind(&multi_id)
    .bind(&account)
    .bind(&owner_id)
    .fetch_one(pool.pool())
    .await
    .expect("seed movement kedua");
    sqlx::query(
        "INSERT INTO financial_cash_movements \
            (store_id, transaction_id, account_id, created_by, direction, amount, \
             occurred_at, reversal_of_id) \
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'outflow', 30000, now(), $5::uuid)",
    )
    .bind(&store_id)
    .bind(&multi_id)
    .bind(&account)
    .bind(&owner_id)
    .bind(&first_movement_id)
    .execute(pool.pool())
    .await
    .expect("seed partial reversal");
    let multi_void = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{multi_id}/void"),
        &json!({ "reason": "Partial reversal" }),
    );
    assert_eq!(multi_void.status, 200, "body={}", multi_void.body);
    let reversals = multi_void.json()["reversalMovements"]
        .as_array()
        .expect("reversalMovements")
        .clone();
    assert_eq!(reversals.len(), 1);
    assert_eq!(reversals[0]["reversalOfId"], second_movement_id);
    let total_movements_for_tx: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_cash_movements WHERE transaction_id = $1::uuid",
    )
    .bind(&multi_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung movement multi");
    assert_eq!(total_movements_for_tx, 4, "dua asal + dua reversal");

    // FIN-03A fixed expense dapat di-void; reminder dan template tidak berubah.
    let template_reply = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates"),
        &json!({
            "name": "Sewa Bulanan",
            "estimatedAmount": 75000,
            "expenseCategoryId": fixed_category,
            "cycleStartDate": "2026-12-30",
            "frequency": "monthly",
        }),
    );
    assert_eq!(template_reply.status, 201, "body={}", template_reply.body);
    let template_id = template_reply.json()["id"]
        .as_str()
        .expect("template id")
        .to_owned();
    let reminders = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders"),
    );
    assert_eq!(reminders.status, 200, "body={}", reminders.body);
    // Gunakan reminder yang jatuh tempo dekat hari ini (anchor 2026-12-30 dapat
    // sudah lewat); buat template dengan anchor tanggal lokal hari ini.
    let today: String =
        sqlx::query_scalar("SELECT ((now() AT TIME ZONE 'Asia/Jakarta')::date)::text")
            .fetch_one(pool.pool())
            .await
            .expect("tanggal lokal");
    let active_template = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates"),
        &json!({
            "name": "Sewa Hari Ini",
            "estimatedAmount": 75000,
            "expenseCategoryId": fixed_category,
            "cycleStartDate": today,
            "frequency": "monthly",
        }),
    );
    assert_eq!(active_template.status, 201, "body={}", active_template.body);
    let active_template_id = active_template.json()["id"]
        .as_str()
        .expect("active template id")
        .to_owned();
    let _ = template_id;
    let reminders = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders"),
    );
    assert_eq!(reminders.status, 200, "body={}", reminders.body);
    let reminder = reminders.json()["data"]
        .as_array()
        .expect("reminder list")
        .iter()
        .find(|r| r["templateId"] == active_template_id)
        .cloned()
        .expect("reminder hari ini");
    let reminder_id = reminder["id"].as_str().expect("reminder id").to_owned();
    assert_eq!(reminder["status"], "pending");

    // Staff boleh mengonfirmasi fixed expense FIN-03A.
    let confirm = auth_post(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}/confirm"),
        &json!({
            "actualAmount": 80000,
            "transactionDate": today,
            "description": "Bayar sewa",
            "accountId": account,
        }),
    );
    assert_eq!(confirm.status, 200, "body={}", confirm.body);
    let fixed_tx_id = confirm.json()["actualTransactionId"]
        .as_str()
        .expect("fixed tx id")
        .to_owned();
    let reminder_before = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}"),
    )
    .json();
    let template_before = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{active_template_id}"),
    )
    .json();
    let fixed_void = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{fixed_tx_id}/void"),
        &json!({ "reason": "Salah akun fixed" }),
    );
    assert_eq!(fixed_void.status, 200, "body={}", fixed_void.body);
    assert_eq!(
        fixed_void.json()["reversalMovements"][0]["direction"],
        "inflow"
    );
    let reminder_after = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}"),
    )
    .json();
    let template_after = auth_get(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{active_template_id}"),
    )
    .json();
    assert_eq!(reminder_after, reminder_before);
    assert_eq!(reminder_after["actualTransactionId"], fixed_tx_id);
    assert_eq!(reminder_after["status"], "confirmed");
    assert_eq!(template_after, template_before);

    // Duplicate void konkuren: tepat satu berhasil, tidak ada reversal ganda.
    let race_tx = create_manual_ok(
        server.addr,
        &owner,
        &store_id,
        &manual_payload(
            "income",
            None,
            &income_category,
            40_000,
            "Race void",
            "2026-12-30T12:00:00Z",
            &account,
        ),
    )
    .await;
    let race_tx_id = race_tx["transaction"]["id"]
        .as_str()
        .expect("race tx id")
        .to_owned();
    let barrier = Arc::new(Barrier::new(2));
    let handle_a = spawn_void_request(
        server.addr,
        owner.clone(),
        store_id.clone(),
        race_tx_id.clone(),
        "Race A".to_owned(),
        Arc::clone(&barrier),
    );
    let handle_b = spawn_void_request(
        server.addr,
        owner.clone(),
        store_id.clone(),
        race_tx_id.clone(),
        "Race B".to_owned(),
        Arc::clone(&barrier),
    );
    let result_a = handle_a.join().expect("join void A");
    let result_b = handle_b.join().expect("join void B");
    let statuses = [result_a.0, result_b.0];
    assert!(
        statuses.contains(&200) && statuses.contains(&409),
        "harus tepat satu 200 dan satu 409, hasil={statuses:?} bodies=({}, {})",
        result_a.1,
        result_b.1
    );
    let race_movements: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_cash_movements WHERE transaction_id = $1::uuid",
    )
    .bind(&race_tx_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung movement race");
    assert_eq!(race_movements, 2, "satu inflow + satu reversal");

    // Kegagalan insert reversal / update transaksi me-rollback seluruh mutasi.
    for (trigger_name, object, event_sql) in [
        (
            "fin04_fail_reversal",
            "financial_cash_movements",
            "BEFORE INSERT ON financial_cash_movements FOR EACH ROW",
        ),
        (
            "fin04_fail_void_update",
            "financial_transactions",
            "BEFORE UPDATE OF status ON financial_transactions FOR EACH ROW",
        ),
    ] {
        let rollback_tx = create_manual_ok(
            server.addr,
            &owner,
            &store_id,
            &manual_payload(
                "income",
                None,
                &income_category,
                55_000,
                "Rollback void",
                "2026-12-30T13:00:00Z",
                &account,
            ),
        )
        .await;
        let rollback_id = rollback_tx["transaction"]["id"]
            .as_str()
            .expect("rollback tx id")
            .to_owned();
        let condition = if trigger_name == "fin04_fail_reversal" {
            format!(
                "IF NEW.store_id = '{store_id}'::uuid AND NEW.reversal_of_id IS NOT NULL THEN RAISE EXCEPTION 'forced reversal failure'; END IF;"
            )
        } else {
            format!(
                "IF NEW.store_id = '{store_id}'::uuid THEN RAISE EXCEPTION 'forced void update failure'; END IF;"
            )
        };
        let function_sql = format!(
            "CREATE OR REPLACE FUNCTION {trigger_name}() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN {condition} RETURN NEW; END; $$"
        );
        sqlx::query(&function_sql)
            .execute(pool.pool())
            .await
            .expect("buat fungsi trigger gagal");
        sqlx::query(&format!(
            "CREATE TRIGGER {trigger_name}_trg {event_sql} EXECUTE FUNCTION {trigger_name}()"
        ))
        .execute(pool.pool())
        .await
        .expect("pasang trigger gagal");
        let failed = auth_post(
            server.addr,
            &owner,
            &format!("/api/v1/stores/{store_id}/financial-transactions/{rollback_id}/void"),
            &json!({ "reason": "Harus rollback" }),
        );
        let _ = sqlx::query(&format!(
            "DROP TRIGGER IF EXISTS {trigger_name}_trg ON {object}"
        ))
        .execute(pool.pool())
        .await;
        let _ = sqlx::query(&format!("DROP FUNCTION IF EXISTS {trigger_name}()"))
            .execute(pool.pool())
            .await;
        assert_eq!(failed.status, 500, "body={}", failed.body);
        assert_eq!(failed.json()["error"]["code"], "INTERNAL_ERROR");
        assert!(
            !failed.body.contains("forced "),
            "detail internal tidak boleh bocor: {}",
            failed.body
        );
        let (status, voided_at, voided_by, void_reason) =
            transaction_status(&pool, &rollback_id).await;
        assert_eq!(status, "posted");
        assert_eq!(voided_at, None);
        assert_eq!(voided_by, None);
        assert_eq!(void_reason, None);
        let reversal_count: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint FROM financial_cash_movements \
             WHERE transaction_id = $1::uuid AND reversal_of_id IS NOT NULL",
        )
        .bind(&rollback_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung reversal rollback");
        assert_eq!(reversal_count, 0);
    }

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn order_price_correction_paid_unpaid_history_and_adjustment() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let owner_b_email = format!("{prefix}-owner-b@example.com");
    assert_eq!(register(server.addr, "Owner", &owner_email).status, 201);
    assert_eq!(register(server.addr, "Staff", &staff_email).status, 201);
    assert_eq!(register(server.addr, "Owner B", &owner_b_email).status, 201);
    let owner = login(server.addr, &owner_email);
    let staff = login(server.addr, &staff_email);
    let owner_b = login(server.addr, &owner_b_email);
    let store_id =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko"), category).await;
    let store_b =
        create_store_via_api(server.addr, &owner_b, &format!("{prefix} Toko B"), category).await;
    let owner_id = user_id(&pool, &owner_email).await;
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;

    let account = default_account(&pool, &store_id).await;
    let bank_account = seed_account(&pool, &store_id, "Bank", "bank", true).await;
    let inactive_account = seed_account(&pool, &store_id, "Lama", "bank", false).await;
    let other_account = default_account(&pool, &store_b).await;

    let product_a = seed_product(&pool, &store_id, "PROD-A", 10_000, 20).await;
    let created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product_a, 2)], &account),
    );
    assert_eq!(created.status, 201, "body={}", created.body);
    let order_id = created.json()["id"].as_str().expect("order id").to_owned();
    let item_id = created.json()["items"][0]["id"]
        .as_str()
        .expect("item id")
        .to_owned();
    let completed = advance_order_to_completed(server.addr, &owner, &store_id, &order_id, true);
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["paymentStatus"], "paid");
    assert_eq!(completed["totalAmount"], 20_000);
    let updated_at = completed["updatedAt"]
        .as_str()
        .expect("updatedAt order")
        .to_owned();

    // Staff tidak boleh koreksi order (403).
    let staff_attempt = auth_post(
        server.addr,
        &staff,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Harga salah",
            &updated_at,
            &[(&item_id, 7_000)],
            Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(staff_attempt.status, 403, "body={}", staff_attempt.body);
    assert_eq!(staff_attempt.json()["error"]["code"], "FORBIDDEN");

    // Request stale -> 409; tanpa/mismatch cash adjustment -> 400; akun
    // nonaktif/lintas toko -> 400. Tidak boleh ada mutasi parsial.
    let before_tx = count_rows(&pool, "financial_transactions", &store_id).await;
    let before_mv = count_rows(&pool, "financial_cash_movements", &store_id).await;
    let stale = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Harga salah",
            "2026-01-01T00:00:00Z",
            &[(&item_id, 7_000)],
            Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(stale.status, 409, "body={}", stale.body);
    assert_eq!(stale.json()["error"]["code"], "CONFLICT");

    let missing_adjustment = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload("Harga salah", &updated_at, &[(&item_id, 7_000)], None),
    );
    assert_eq!(
        missing_adjustment.status, 400,
        "body={}",
        missing_adjustment.body
    );
    assert!(
        missing_adjustment.json()["error"]["fields"]["cashAdjustment"].is_string(),
        "body={}",
        missing_adjustment.body
    );

    for (amount, bad_account) in [
        (5_000, bank_account.as_str()),
        (6_000, inactive_account.as_str()),
        (6_000, other_account.as_str()),
    ] {
        let reply = auth_post(
            server.addr,
            &owner,
            &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
            &correction_payload(
                "Harga salah",
                &updated_at,
                &[(&item_id, 7_000)],
                Some((amount, bad_account, "2026-12-30T10:00:00Z")),
            ),
        );
        assert_eq!(reply.status, 400, "body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "VALIDATION_ERROR");
    }

    let no_change = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload("Tanpa perubahan", &updated_at, &[(&item_id, 10_000)], None),
    );
    assert_eq!(no_change.status, 400, "body={}", no_change.body);

    let unknown_item = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Item salah",
            &updated_at,
            &[("00000000-0000-4000-8000-000000000999", 7_000)],
            Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(unknown_item.status, 400, "body={}", unknown_item.body);
    assert_eq!(
        count_rows(&pool, "financial_transactions", &store_id).await,
        before_tx
    );
    assert_eq!(
        count_rows(&pool, "financial_cash_movements", &store_id).await,
        before_mv
    );

    // Owner koreksi paid order turun harga: refund 6000, replacement 14000.
    let corrected = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "  Harga salah input  ",
            &updated_at,
            &[(&item_id, 7_000)],
            Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(corrected.status, 200, "body={}", corrected.body);
    let corrected_json = corrected.json();
    assert_eq!(corrected_json["order"]["totalAmount"], 14_000);
    assert_eq!(corrected_json["order"]["status"], "completed");
    assert_eq!(corrected_json["order"]["paymentStatus"], "paid");
    assert_eq!(corrected_json["order"]["items"][0]["productId"], product_a);
    assert_eq!(corrected_json["order"]["items"][0]["quantity"], 2);
    assert_eq!(corrected_json["order"]["items"][0]["unitPrice"], 7_000);
    assert_eq!(corrected_json["order"]["items"][0]["lineTotal"], 14_000);
    assert_eq!(corrected_json["voidedTransaction"]["status"], "void");
    assert_eq!(corrected_json["voidedTransaction"]["amount"], 20_000);
    assert_eq!(
        corrected_json["voidedTransaction"]["voidReason"],
        "Harga salah input"
    );
    assert_eq!(corrected_json["replacementTransaction"]["status"], "posted");
    assert_eq!(corrected_json["replacementTransaction"]["amount"], 14_000);
    assert_eq!(
        corrected_json["replacementTransaction"]["sourceType"],
        "order_completion"
    );
    assert_eq!(
        corrected_json["replacementTransaction"]["orderId"],
        order_id
    );
    assert_eq!(
        corrected_json["reversalMovements"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        corrected_json["reversalMovements"][0]["direction"],
        "outflow"
    );
    assert_eq!(corrected_json["reversalMovements"][0]["amount"], 20_000);
    assert_eq!(
        corrected_json["correctionMovements"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        corrected_json["correctionMovements"][0]["direction"],
        "inflow"
    );
    assert_eq!(corrected_json["correctionMovements"][0]["amount"], 14_000);
    assert_eq!(
        corrected_json["correctionMovements"][0]["accountId"],
        account
    );

    let old_tx_id = corrected_json["voidedTransaction"]["id"]
        .as_str()
        .expect("old tx id")
        .to_owned();
    let replacement_tx_id = corrected_json["replacementTransaction"]["id"]
        .as_str()
        .expect("replacement tx id")
        .to_owned();

    // Histori koreksi, item, total, alasan, aktor, dan cash adjustment tersimpan.
    let correction_row: (String, String, i64, i64, String, String) = sqlx::query_as(
        "SELECT order_id::text, reason, old_total_amount, new_total_amount, \
                voided_transaction_id::text, replacement_transaction_id::text \
         FROM order_financial_corrections WHERE replacement_transaction_id = $1::uuid",
    )
    .bind(&replacement_tx_id)
    .fetch_one(pool.pool())
    .await
    .expect("histori koreksi");
    assert_eq!(correction_row.0, order_id);
    assert_eq!(correction_row.1, "Harga salah input");
    assert_eq!(correction_row.2, 20_000);
    assert_eq!(correction_row.3, 14_000);
    assert_eq!(correction_row.4, old_tx_id);
    assert_eq!(correction_row.5, replacement_tx_id);
    let item_history: (String, i32, i64, i64) = sqlx::query_as(
        "SELECT order_item_id::text, quantity, old_unit_price, new_unit_price \
         FROM order_financial_correction_items \
         WHERE correction_id = (SELECT id FROM order_financial_corrections \
                                WHERE replacement_transaction_id = $1::uuid)",
    )
    .bind(&replacement_tx_id)
    .fetch_one(pool.pool())
    .await
    .expect("histori item koreksi");
    assert_eq!(item_history, (item_id.clone(), 2, 10_000, 7_000));
    let adjustment: (String, i64, String, String) = sqlx::query_as(
        "SELECT adjustment_type, amount, account_id::text, created_by::text \
         FROM order_financial_cash_adjustments \
         WHERE correction_id = (SELECT id FROM order_financial_corrections \
                                WHERE replacement_transaction_id = $1::uuid)",
    )
    .bind(&replacement_tx_id)
    .fetch_one(pool.pool())
    .await
    .expect("cash adjustment koreksi");
    assert_eq!(
        adjustment,
        (
            "refund".to_owned(),
            6_000,
            bank_account.clone(),
            owner_id.clone()
        )
    );

    // Hanya satu income posted per order; baris lama tetap void.
    let posted_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions \
         WHERE store_id = $1::uuid AND order_id = $2::uuid \
           AND source_type = 'order_completion' AND status = 'posted'",
    )
    .bind(&store_id)
    .bind(&order_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung posted");
    assert_eq!(posted_count, 1);
    let old_status = transaction_status(&pool, &old_tx_id).await;
    assert_eq!(old_status.0, "void");

    // Retry request stale/duplikat ditolak 409 tanpa koreksi ganda.
    let retry_stale = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Ulangi",
            &updated_at,
            &[(&item_id, 7_000)],
            Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(retry_stale.status, 409, "body={}", retry_stale.body);

    // Koreksi bertahap berikutnya (harga naik) memakai updatedAt terbaru dan
    // menghasilkan additional_receipt.
    let new_updated_at = corrected_json["order"]["updatedAt"]
        .as_str()
        .expect("updatedAt baru")
        .to_owned();
    let raised = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Harga naik",
            &new_updated_at,
            &[(&item_id, 8_000)],
            Some((2_000, &bank_account, "2026-12-30T11:00:00Z")),
        ),
    );
    assert_eq!(raised.status, 200, "body={}", raised.body);
    assert_eq!(raised.json()["order"]["totalAmount"], 16_000);
    assert_eq!(raised.json()["replacementTransaction"]["amount"], 16_000);
    let raised_replacement = raised.json()["replacementTransaction"]["id"]
        .as_str()
        .expect("raised replacement id")
        .to_owned();
    let adjustment_2: (String, i64) = sqlx::query_as(
        "SELECT adjustment_type, amount FROM order_financial_cash_adjustments \
         WHERE correction_id = (SELECT id FROM order_financial_corrections \
                                WHERE replacement_transaction_id = $1::uuid)",
    )
    .bind(&raised_replacement)
    .fetch_one(pool.pool())
    .await
    .expect("adjustment kedua");
    assert_eq!(adjustment_2, ("additional_receipt".to_owned(), 2_000));
    let old_replacement_status = transaction_status(&pool, &replacement_tx_id).await;
    assert_eq!(old_replacement_status.0, "void");

    // Endpoint void generik menolak order_completion (409).
    let generic_void = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{raised_replacement}/void"),
        &json!({ "reason": "Tidak boleh" }),
    );
    assert_eq!(generic_void.status, 409, "body={}", generic_void.body);
    assert_eq!(generic_void.json()["error"]["code"], "CONFLICT");

    // Order unpaid: replacement tanpa cash movement dan tanpa adjustment.
    let product_b = seed_product(&pool, &store_id, "PROD-B", 5_000, 20).await;
    let unpaid_created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product_b, 2)], &account),
    );
    assert_eq!(unpaid_created.status, 201, "body={}", unpaid_created.body);
    let unpaid_order_id = unpaid_created.json()["id"]
        .as_str()
        .expect("unpaid order id")
        .to_owned();
    let unpaid_item_id = unpaid_created.json()["items"][0]["id"]
        .as_str()
        .expect("unpaid item id")
        .to_owned();
    let unpaid_completed =
        advance_order_to_completed(server.addr, &owner, &store_id, &unpaid_order_id, false);
    assert_eq!(unpaid_completed["paymentStatus"], "unpaid");
    let unpaid_updated_at = unpaid_completed["updatedAt"]
        .as_str()
        .expect("unpaid updatedAt")
        .to_owned();
    let unpaid_corrected = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{unpaid_order_id}/financial-correction"),
        &correction_payload(
            "Harga unpaid",
            &unpaid_updated_at,
            &[(&unpaid_item_id, 6_000)],
            None,
        ),
    );
    assert_eq!(
        unpaid_corrected.status, 200,
        "body={}",
        unpaid_corrected.body
    );
    assert_eq!(unpaid_corrected.json()["order"]["totalAmount"], 12_000);
    assert_eq!(
        unpaid_corrected.json()["reversalMovements"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    assert_eq!(
        unpaid_corrected.json()["correctionMovements"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    let unpaid_corrected_json = unpaid_corrected.json();
    let unpaid_replacement_id = unpaid_corrected_json["replacementTransaction"]["id"]
        .as_str()
        .expect("unpaid replacement id");
    let unpaid_movement_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_cash_movements WHERE transaction_id = $1::uuid",
    )
    .bind(unpaid_replacement_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung movement unpaid replacement");
    assert_eq!(unpaid_movement_count, 0);

    // Total tidak berubah (dua item saling meniadakan) pada order paid tidak
    // memerlukan cash adjustment dan tidak membuat baris adjustment.
    let product_c = seed_product(&pool, &store_id, "PROD-C", 4_000, 20).await;
    let same_created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product_b, 1), (&product_c, 1)], &account),
    );
    assert_eq!(same_created.status, 201, "body={}", same_created.body);
    let same_created_json = same_created.json();
    let same_order_id = same_created_json["id"]
        .as_str()
        .expect("same order id")
        .to_owned();
    let same_items = same_created_json["items"]
        .as_array()
        .expect("same order items");
    let same_item_b = same_items[0]["id"].as_str().expect("item b id").to_owned();
    let same_item_c = same_items[1]["id"].as_str().expect("item c id").to_owned();
    let same_price_b = same_items[0]["unitPrice"].as_i64().expect("item b price");
    let same_price_c = same_items[1]["unitPrice"].as_i64().expect("item c price");
    assert_ne!(same_price_b, same_price_c);
    let same_completed =
        advance_order_to_completed(server.addr, &owner, &store_id, &same_order_id, true);
    let same_updated_at = same_completed["updatedAt"]
        .as_str()
        .expect("same updatedAt")
        .to_owned();
    let same_reply = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{same_order_id}/financial-correction"),
        &correction_payload(
            "Geser harga",
            &same_updated_at,
            &[(&same_item_b, same_price_c), (&same_item_c, same_price_b)],
            None,
        ),
    );
    assert_eq!(same_reply.status, 200, "body={}", same_reply.body);
    assert_eq!(same_reply.json()["order"]["totalAmount"], 9_000);
    let same_replacement_id = same_reply.json()["replacementTransaction"]["id"]
        .as_str()
        .expect("same replacement id")
        .to_owned();
    let same_adjustment_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM order_financial_cash_adjustments \
         WHERE correction_id = (SELECT id FROM order_financial_corrections \
                                WHERE replacement_transaction_id = $1::uuid)",
    )
    .bind(&same_replacement_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung adjustment total sama");
    assert_eq!(same_adjustment_count, 0);
    let same_posted: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions \
         WHERE order_id = $1::uuid AND status = 'posted'",
    )
    .bind(&same_order_id)
    .fetch_one(pool.pool())
    .await
    .expect("posted total sama");
    assert_eq!(same_posted, 1);

    // Refunded order ditolak 409; order belum completed ditolak 409; lintas
    // toko ditolak 404; body field asing/UUID salah ditolak 400.
    let refunded_order = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product_b, 1)], &account),
    );
    assert_eq!(refunded_order.status, 201);
    let refunded_order_id = refunded_order.json()["id"]
        .as_str()
        .expect("refunded order id")
        .to_owned();
    let refunded_item_id = refunded_order.json()["items"][0]["id"]
        .as_str()
        .expect("refunded item id")
        .to_owned();
    let refunded_completed =
        advance_order_to_completed(server.addr, &owner, &store_id, &refunded_order_id, true);
    let refunded_updated_at = refunded_completed["updatedAt"]
        .as_str()
        .expect("refunded updatedAt")
        .to_owned();
    let refund_patch = patch_order_http(
        server.addr,
        &owner,
        &store_id,
        &refunded_order_id,
        &json!({ "paymentStatus": "refunded" }),
    );
    assert_eq!(refund_patch.status, 200, "body={}", refund_patch.body);
    let refunded_after = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{refunded_order_id}"),
    )
    .json();
    let refunded_updated_at_2 = refunded_after["updatedAt"]
        .as_str()
        .expect("refunded updatedAt 2")
        .to_owned();
    let _ = refunded_updated_at;
    let refunded_correction = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{refunded_order_id}/financial-correction"),
        &correction_payload(
            "Refunded",
            &refunded_updated_at_2,
            &[(&refunded_item_id, 4_500)],
            Some((500, &bank_account, "2026-12-30T10:00:00Z")),
        ),
    );
    assert_eq!(
        refunded_correction.status, 409,
        "body={}",
        refunded_correction.body
    );

    let pending_order = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product_b, 1)], &account),
    );
    assert_eq!(pending_order.status, 201);
    let pending_order_id = pending_order.json()["id"]
        .as_str()
        .expect("pending order id")
        .to_owned();
    let pending_item_id = pending_order.json()["items"][0]["id"]
        .as_str()
        .expect("pending item id")
        .to_owned();
    let pending_updated_at = pending_order.json()["updatedAt"]
        .as_str()
        .expect("pending updatedAt")
        .to_owned();
    let pending_correction = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{pending_order_id}/financial-correction"),
        &correction_payload(
            "Belum completed",
            &pending_updated_at,
            &[(&pending_item_id, 4_500)],
            None,
        ),
    );
    assert_eq!(
        pending_correction.status, 409,
        "body={}",
        pending_correction.body
    );

    let cross_store = auth_post(
        server.addr,
        &owner_b,
        &format!("/api/v1/stores/{store_b}/orders/{order_id}/financial-correction"),
        &correction_payload("Lintas toko", &new_updated_at, &[(&item_id, 7_000)], None),
    );
    assert_eq!(cross_store.status, 404, "body={}", cross_store.body);
    let invalid_uuid = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/bukan-uuid/financial-correction"),
        &correction_payload("x", &new_updated_at, &[(&item_id, 8_000)], None),
    );
    assert_eq!(invalid_uuid.status, 400);

    let latest_order = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
    )
    .json();
    let latest_updated_at = latest_order["updatedAt"]
        .as_str()
        .expect("latest updatedAt")
        .to_owned();
    let mut foreign_body = correction_payload(
        "Field asing",
        &latest_updated_at,
        &[(&item_id, 9_000)],
        Some((4_000, &bank_account, "2026-12-30T12:00:00Z")),
    );
    foreign_body["storeId"] = json!(store_b);
    let foreign_reply = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &foreign_body,
    );
    assert_eq!(foreign_reply.status, 400, "body={}", foreign_reply.body);

    // Kegagalan di tengah koreksi me-rollback order, histori, income lama,
    // reversal, dan replacement sekaligus.
    let tx_before = count_rows(&pool, "financial_transactions", &store_id).await;
    let mv_before = count_rows(&pool, "financial_cash_movements", &store_id).await;
    let order_before = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
    )
    .json();
    let fail_function = format!(
        "CREATE OR REPLACE FUNCTION fin04_fail_correction() RETURNS trigger LANGUAGE plpgsql AS $$ \
         BEGIN IF NEW.store_id = '{store_id}'::uuid THEN RAISE EXCEPTION 'forced correction failure'; END IF; RETURN NEW; END; $$"
    );
    sqlx::query(&fail_function)
        .execute(pool.pool())
        .await
        .expect("buat fungsi gagal koreksi");
    sqlx::query(
        "CREATE TRIGGER fin04_fail_correction_trg BEFORE INSERT ON order_financial_corrections \
         FOR EACH ROW EXECUTE FUNCTION fin04_fail_correction()",
    )
    .execute(pool.pool())
    .await
    .expect("pasang trigger gagal koreksi");
    let failed_correction = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
        &correction_payload(
            "Harus rollback",
            &latest_updated_at,
            &[(&item_id, 9_000)],
            Some((2_000, &bank_account, "2026-12-30T13:00:00Z")),
        ),
    );
    let _ = sqlx::query(
        "DROP TRIGGER IF EXISTS fin04_fail_correction_trg ON order_financial_corrections",
    )
    .execute(pool.pool())
    .await;
    let _ = sqlx::query("DROP FUNCTION IF EXISTS fin04_fail_correction()")
        .execute(pool.pool())
        .await;
    assert_eq!(
        failed_correction.status, 500,
        "body={}",
        failed_correction.body
    );
    assert_eq!(failed_correction.json()["error"]["code"], "INTERNAL_ERROR");
    assert!(
        !failed_correction.body.contains("forced "),
        "detail internal tidak boleh bocor: {}",
        failed_correction.body
    );
    let order_after = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/orders/{order_id}"),
    )
    .json();
    assert_eq!(order_after["totalAmount"], order_before["totalAmount"]);
    assert_eq!(order_after["updatedAt"], order_before["updatedAt"]);
    assert_eq!(order_after["items"][0]["unitPrice"], 8_000);
    assert_eq!(
        count_rows(&pool, "financial_transactions", &store_id).await,
        tx_before
    );
    assert_eq!(
        count_rows(&pool, "financial_cash_movements", &store_id).await,
        mv_before
    );
    let posted_now: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions \
         WHERE order_id = $1::uuid AND status = 'posted'",
    )
    .bind(&order_id)
    .fetch_one(pool.pool())
    .await
    .expect("posted setelah rollback");
    assert_eq!(posted_now, 1);

    cleanup_store(&pool, &store_id).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_order_corrections_are_serialized_by_expected_updated_at() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    assert_eq!(register(server.addr, "Owner", &owner_email).status, 201);
    let owner = login(server.addr, &owner_email);
    let store_id =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko"), category).await;
    let product = seed_product(&pool, &store_id, "PROD-A", 10_000, 10).await;
    let bank_account = default_account(&pool, &store_id).await;
    let created = create_order_http(
        server.addr,
        &owner,
        &store_id,
        &order_payload(&[(&product, 2)], &bank_account),
    );
    assert_eq!(created.status, 201);
    let order_id = created.json()["id"].as_str().expect("order id").to_owned();
    let item_id = created.json()["items"][0]["id"]
        .as_str()
        .expect("item id")
        .to_owned();
    let completed = advance_order_to_completed(server.addr, &owner, &store_id, &order_id, true);
    let updated_at = completed["updatedAt"]
        .as_str()
        .expect("updatedAt")
        .to_owned();

    let payload_a = correction_payload(
        "Konkuren A",
        &updated_at,
        &[(&item_id, 7_000)],
        Some((6_000, &bank_account, "2026-12-30T10:00:00Z")),
    );
    let payload_b = correction_payload(
        "Konkuren B",
        &updated_at,
        &[(&item_id, 8_000)],
        Some((4_000, &bank_account, "2026-12-30T10:00:00Z")),
    );
    let barrier = Arc::new(Barrier::new(2));
    let spawn = |payload: Value| {
        let addr = server.addr;
        let token = owner.clone();
        let store_id = store_id.clone();
        let order_id = order_id.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            let reply = auth_post(
                addr,
                &token,
                &format!("/api/v1/stores/{store_id}/orders/{order_id}/financial-correction"),
                &payload,
            );
            (reply.status, reply.body)
        })
    };
    let handle_a = spawn(payload_a);
    let handle_b = spawn(payload_b);
    let result_a = handle_a.join().expect("join koreksi A");
    let result_b = handle_b.join().expect("join koreksi B");
    let statuses = [result_a.0, result_b.0];
    assert!(
        statuses.contains(&200) && statuses.contains(&409),
        "harus tepat satu 200 dan satu 409, hasil={statuses:?} bodies=({}, {})",
        result_a.1,
        result_b.1
    );
    let posted_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions \
         WHERE order_id = $1::uuid AND status = 'posted'",
    )
    .bind(&order_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung posted setelah race");
    assert_eq!(posted_count, 1);
    let correction_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM order_financial_corrections WHERE order_id = $1::uuid",
    )
    .bind(&order_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung koreksi");
    assert_eq!(correction_count, 1);
    let reversal_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_cash_movements \
         WHERE store_id = $1::uuid AND reversal_of_id IS NOT NULL",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung reversal");
    assert_eq!(reversal_count, 1);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}
