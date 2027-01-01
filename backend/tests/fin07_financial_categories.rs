//! Integration test FIN-07 melalui router Axum aktif dan PostgreSQL nyata:
//! daftar, buat, ubah nama, aktivasi/deaktivasi kategori finansial toko,
//! filter, otorisasi owner/staff, isolasi tenant, perlindungan kategori
//! sistem, integrasi FIN-04/FIN-03A, konkurensi, dan rollback kegagalan DB.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0011` atau lebih baru.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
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
    format!("fin07-{tag}-{}-{nanos}-{counter}", std::process::id())
}

struct TestServer {
    addr: SocketAddr,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(state: AppState) -> Self {
        let app = build_router(state);
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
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

fn auth_post_empty(addr: SocketAddr, token: &str, path: &str) -> Reply {
    let auth = format!("Bearer {token}");
    request(addr, "POST", path, &[("Authorization", &auth)], None)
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
        common::optional_test_database_tls("fin07_financial_categories")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin07_financial_categories",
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
         WHERE version = '0011_fixed_expense_templates_reminders.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0011");
    assert!(
        migration_applied.is_some(),
        "migrasi 0011 belum diterapkan; jalankan `cargo run --bin migrate` pada database test"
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

async fn category_count(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM financial_categories WHERE store_id = $1::uuid")
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung kategori toko")
}

async fn cleanup_store(pool: &SqlxPool, store_id: &str) {
    for statement in [
        "DELETE FROM fixed_expense_reminders WHERE store_id = $1::uuid",
        "DELETE FROM fixed_expense_templates WHERE store_id = $1::uuid",
        "DELETE FROM financial_cash_movements WHERE store_id = $1::uuid",
        "DELETE FROM financial_transactions WHERE store_id = $1::uuid",
        "DELETE FROM financial_categories WHERE store_id = $1::uuid",
        "DELETE FROM financial_accounts WHERE store_id = $1::uuid",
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

fn create_category_body(addr: SocketAddr, token: &str, store_id: &str, body: Value) -> Reply {
    auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/financial-categories"),
        &body,
    )
}

fn list_categories(addr: SocketAddr, token: &str, store_id: &str, query: &str) -> Reply {
    let suffix = if query.is_empty() {
        String::new()
    } else {
        format!("?{query}")
    };
    auth_get(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/financial-categories{suffix}"),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_category_crud_filtering_and_system_protection() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (_, token) = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_store_id, "Toko FIN-07 A").await;

    // 1) Kategori sistem/default Penjualan (FIN-02) dan Other (FIN-08) terbaca.
    let initial = list_categories(addr, &token, &store_id, "");
    assert_eq!(initial.status, 200, "list awal: {}", initial.body);
    let initial_data = initial.json()["data"]
        .as_array()
        .expect("data awal")
        .clone();
    assert_eq!(initial_data.len(), 2);
    let other = initial_data
        .iter()
        .find(|item| item["name"] == "Other")
        .cloned()
        .expect("kategori sistem Other");
    assert_eq!(other["transactionType"], "expense");
    assert_eq!(other["expenseType"], "fixed");
    assert_eq!(other["isSystem"], true);
    assert_eq!(other["isActive"], true);
    assert_eq!(other["isDefault"], false);
    let system = initial_data
        .iter()
        .find(|item| item["name"] == "Penjualan")
        .cloned()
        .expect("kategori sistem Penjualan");
    assert_eq!(system["name"], "Penjualan");
    assert_eq!(system["storeId"], store_id);
    assert_eq!(system["transactionType"], "income");
    assert!(system["expenseType"].is_null());
    assert_eq!(system["isSystem"], true);
    assert_eq!(system["isActive"], true);
    assert_eq!(system["isDefault"], true);
    let system_id = system["id"].as_str().expect("id sistem").to_owned();
    let system_created_at = system["createdAt"].as_str().expect("createdAt").to_owned();
    assert!(!system_created_at.is_empty());
    assert!(
        system["updatedAt"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );

    // 2) Create income, expense fixed, expense variable.
    let income_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "  Bunga Bank  ", "transactionType": "income" }),
    );
    assert_eq!(
        income_reply.status, 201,
        "create income: {}",
        income_reply.body
    );
    let income = income_reply.json()["category"].clone();
    assert_eq!(income["name"], "Bunga Bank");
    assert_eq!(income["transactionType"], "income");
    assert!(income["expenseType"].is_null());
    assert_eq!(income["isSystem"], false);
    assert_eq!(income["isActive"], true);
    assert_eq!(income["isDefault"], false);
    assert_eq!(income["storeId"], store_id);
    assert!(income["id"].as_str().is_some_and(|id| !id.is_empty()));

    // income dengan expenseType null eksplisit tetap diterima.
    let income_null = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Lain", "transactionType": "income", "expenseType": null }),
    );
    assert_eq!(
        income_null.status, 201,
        "create income null: {}",
        income_null.body
    );

    let fixed_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Sewa", "transactionType": "expense", "expenseType": "fixed" }),
    );
    assert_eq!(
        fixed_reply.status, 201,
        "create fixed: {}",
        fixed_reply.body
    );
    let fixed = fixed_reply.json()["category"].clone();
    assert_eq!(fixed["transactionType"], "expense");
    assert_eq!(fixed["expenseType"], "fixed");
    assert_eq!(fixed["isSystem"], false);
    assert_eq!(fixed["isActive"], true);
    assert_eq!(fixed["isDefault"], false);
    let fixed_id = fixed["id"].as_str().expect("id fixed").to_owned();

    let variable_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Kemasan", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(
        variable_reply.status, 201,
        "create variable: {}",
        variable_reply.body
    );
    let variable = variable_reply.json()["category"].clone();
    assert_eq!(variable["name"], "Kemasan");
    assert_eq!(variable["transactionType"], "expense");
    assert_eq!(variable["expenseType"], "variable");
    assert_eq!(variable["isSystem"], false);
    assert_eq!(variable["isActive"], true);
    assert_eq!(variable["isDefault"], false);
    let variable_id = variable["id"].as_str().expect("id variable").to_owned();

    // Duplicate name diizinkan oleh schema.
    let duplicate_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Kemasan", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(
        duplicate_reply.status, 201,
        "duplicate name: {}",
        duplicate_reply.body
    );
    assert_eq!(category_count(&pool, &store_id).await, 7);

    // Row database sesuai respons.
    let row: (String, String, Option<String>, bool, bool, bool) = sqlx::query_as(
        "SELECT name, transaction_type, expense_type, is_system, is_active, is_default \
         FROM financial_categories WHERE id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&variable_id)
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("row kategori variable");
    assert_eq!(row.0, "Kemasan");
    assert_eq!(row.1, "expense");
    assert_eq!(row.2.as_deref(), Some("variable"));
    assert!(!row.3);
    assert!(row.4);
    assert!(!row.5);

    // 3) Urutan stabil: transaction_type ASC, expense_type ASC NULLS FIRST, name ASC, id ASC.
    let all = list_categories(addr, &token, &store_id, "");
    assert_eq!(all.status, 200);
    let names: Vec<(String, Option<String>, String)> = all.json()["data"]
        .as_array()
        .expect("data semua")
        .iter()
        .map(|item| {
            (
                item["transactionType"].as_str().expect("tipe").to_owned(),
                item["expenseType"].as_str().map(str::to_owned),
                item["name"].as_str().expect("nama").to_owned(),
            )
        })
        .collect();
    let expected = vec![
        (
            "expense".to_owned(),
            Some("fixed".to_owned()),
            "Other".to_owned(),
        ),
        (
            "expense".to_owned(),
            Some("fixed".to_owned()),
            "Sewa".to_owned(),
        ),
        (
            "expense".to_owned(),
            Some("variable".to_owned()),
            "Kemasan".to_owned(),
        ),
        (
            "expense".to_owned(),
            Some("variable".to_owned()),
            "Kemasan".to_owned(),
        ),
        ("income".to_owned(), None, "Bunga Bank".to_owned()),
        ("income".to_owned(), None, "Lain".to_owned()),
        ("income".to_owned(), None, "Penjualan".to_owned()),
    ];
    assert_eq!(names, expected);

    // 4) Filter transactionType / expenseType / isActive dan kombinasinya.
    let income_only = list_categories(addr, &token, &store_id, "transactionType=income");
    assert_eq!(income_only.status, 200);
    let income_data = income_only.json()["data"]
        .as_array()
        .expect("income data")
        .clone();
    assert_eq!(income_data.len(), 3);
    assert!(
        income_data
            .iter()
            .all(|item| item["transactionType"] == "income")
    );

    let fixed_only = list_categories(addr, &token, &store_id, "expenseType=fixed");
    assert_eq!(fixed_only.status, 200);
    let fixed_data = fixed_only.json()["data"]
        .as_array()
        .expect("fixed data")
        .clone();
    assert_eq!(fixed_data.len(), 2);
    assert!(fixed_data.iter().any(|item| item["id"] == fixed_id));
    assert!(fixed_data.iter().any(|item| item["name"] == "Other"));
    assert!(
        fixed_data
            .iter()
            .all(|item| item["transactionType"] == "expense")
    );

    let variable_only = list_categories(addr, &token, &store_id, "expenseType=variable");
    assert_eq!(variable_only.status, 200);
    let variable_data = variable_only.json()["data"]
        .as_array()
        .expect("variable data")
        .clone();
    assert_eq!(variable_data.len(), 2);
    assert!(
        variable_data
            .iter()
            .all(|item| item["expenseType"] == "variable")
    );

    let expense_income_combo = list_categories(
        addr,
        &token,
        &store_id,
        "transactionType=expense&expenseType=fixed",
    );
    assert_eq!(expense_income_combo.status, 200);
    assert_eq!(
        expense_income_combo.json()["data"]
            .as_array()
            .expect("combo data")
            .len(),
        2
    );

    // 5) Rename kategori biasa; klasifikasi tidak berubah.
    let rename_reply = auth_patch(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}"),
        &json!({ "name": "  Kemasan Baru  " }),
    );
    assert_eq!(rename_reply.status, 200, "rename: {}", rename_reply.body);
    let renamed = rename_reply.json()["category"].clone();
    assert_eq!(renamed["id"], variable_id);
    assert_eq!(renamed["name"], "Kemasan Baru");
    assert_eq!(renamed["transactionType"], "expense");
    assert_eq!(renamed["expenseType"], "variable");
    assert_eq!(renamed["isActive"], true);
    assert_eq!(renamed["isSystem"], false);
    assert_eq!(renamed["isDefault"], false);
    assert!(
        renamed["updatedAt"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    let row_after_rename: (String, String, Option<String>) = sqlx::query_as(
        "SELECT name, transaction_type, expense_type \
         FROM financial_categories WHERE id = $1::uuid",
    )
    .bind(&variable_id)
    .fetch_one(pool.pool())
    .await
    .expect("row setelah rename");
    assert_eq!(row_after_rename.0, "Kemasan Baru");
    assert_eq!(row_after_rename.1, "expense");
    assert_eq!(row_after_rename.2.as_deref(), Some("variable"));

    // 6) Deactivate/activate idempotent, row/ID sama, list default memuat nonaktif.
    let deactivate_reply = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}/deactivate"),
    );
    assert_eq!(
        deactivate_reply.status, 200,
        "deactivate: {}",
        deactivate_reply.body
    );
    let deactivated = deactivate_reply.json()["category"].clone();
    assert_eq!(deactivated["id"], variable_id);
    assert_eq!(deactivated["isActive"], false);
    assert_eq!(deactivated["name"], "Kemasan Baru");

    let deactivate_again = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}/deactivate"),
    );
    assert_eq!(deactivate_again.status, 200);
    assert_eq!(deactivate_again.json()["category"]["id"], variable_id);
    assert_eq!(deactivate_again.json()["category"]["isActive"], false);
    assert_eq!(category_count(&pool, &store_id).await, 7);

    let list_default = list_categories(addr, &token, &store_id, "");
    let default_data = list_default.json()["data"]
        .as_array()
        .expect("data default")
        .clone();
    assert_eq!(default_data.len(), 7);
    assert!(
        default_data
            .iter()
            .any(|item| item["id"] == variable_id && item["isActive"] == false)
    );

    let active_only = list_categories(addr, &token, &store_id, "isActive=true");
    assert_eq!(active_only.status, 200);
    assert_eq!(
        active_only.json()["data"]
            .as_array()
            .expect("data aktif")
            .len(),
        6
    );
    let inactive_only = list_categories(addr, &token, &store_id, "isActive=false");
    assert_eq!(inactive_only.status, 200);
    let inactive_data = inactive_only.json()["data"]
        .as_array()
        .expect("data nonaktif")
        .clone();
    assert_eq!(inactive_data.len(), 1);
    assert_eq!(inactive_data[0]["id"], variable_id);

    let combined = list_categories(
        addr,
        &token,
        &store_id,
        "transactionType=expense&expenseType=variable&isActive=false",
    );
    assert_eq!(combined.status, 200);
    assert_eq!(
        combined.json()["data"]
            .as_array()
            .expect("data kombinasi")
            .len(),
        1
    );

    let activate_reply = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}/activate"),
    );
    assert_eq!(
        activate_reply.status, 200,
        "activate: {}",
        activate_reply.body
    );
    assert_eq!(activate_reply.json()["category"]["isActive"], true);
    assert_eq!(activate_reply.json()["category"]["id"], variable_id);
    let activate_again = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}/activate"),
    );
    assert_eq!(activate_again.status, 200);
    assert_eq!(activate_again.json()["category"]["isActive"], true);
    assert_eq!(category_count(&pool, &store_id).await, 7);

    // 7) Kategori sistem tidak dapat diubah/dinonaktifkan/diaktifkan -> 409.
    for reply in [
        auth_patch(
            addr,
            &token,
            &format!("/api/v1/stores/{store_id}/financial-categories/{system_id}"),
            &json!({ "name": "Diubah" }),
        ),
        auth_post_empty(
            addr,
            &token,
            &format!("/api/v1/stores/{store_id}/financial-categories/{system_id}/deactivate"),
        ),
        auth_post_empty(
            addr,
            &token,
            &format!("/api/v1/stores/{store_id}/financial-categories/{system_id}/activate"),
        ),
    ] {
        assert_eq!(reply.status, 409, "sistem ditolak: {}", reply.body);
        assert_eq!(reply.error_code(), "CONFLICT");
    }
    let system_after: (String, bool, bool, bool) = sqlx::query_as(
        "SELECT name, is_active, is_system, is_default \
         FROM financial_categories WHERE id = $1::uuid",
    )
    .bind(&system_id)
    .fetch_one(pool.pool())
    .await
    .expect("row sistem setelah mutasi ditolak");
    assert_eq!(system_after.0, "Penjualan");
    assert!(system_after.1);
    assert!(system_after.2);
    assert!(system_after.3);

    // 8) Filter tidak valid -> 400 VALIDATION_ERROR.
    for query in [
        "transactionType=transfer",
        "expenseType=lainnya",
        "isActive=yes",
        "transactionType=income&expenseType=fixed",
        "transactionType=income&expenseType=variable",
        "unknown=1",
    ] {
        let reply = list_categories(addr, &token, &store_id, query);
        assert_eq!(reply.status, 400, "query {query}: {}", reply.body);
        assert_eq!(reply.error_code(), "VALIDATION_ERROR");
    }

    // 9) UUID tidak valid -> 400.
    let bad_store = auth_get(
        addr,
        &token,
        "/api/v1/stores/bukan-uuid/financial-categories",
    );
    assert_eq!(bad_store.status, 400);
    let bad_category = auth_patch(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/bukan-uuid"),
        &json!({ "name": "X" }),
    );
    assert_eq!(bad_category.status, 400);

    // 10) Tanpa token -> 401.
    let unauthenticated = request(
        addr,
        "GET",
        &format!("/api/v1/stores/{store_id}/financial-categories"),
        &[],
        None,
    );
    assert_eq!(unauthenticated.status, 401);

    // 11) Pengguna nonaktif -> 401.
    sqlx::query("UPDATE users SET is_active = false WHERE email = $1")
        .bind(&owner_email)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan user uji");
    let inactive = list_categories(addr, &token, &store_id, "");
    assert_eq!(inactive.status, 401, "user nonaktif: {}", inactive.body);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorization_tenant_isolation_and_validation() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;

    let owner_a_email = format!("{prefix}-ownera@example.com");
    let (_, owner_a_token) = register_and_login(addr, &owner_a_email).await;
    let store_a = create_store(addr, &owner_a_token, category_store_id, "Toko FIN-07 A").await;

    let owner_b_email = format!("{prefix}-ownerb@example.com");
    let (_, owner_b_token) = register_and_login(addr, &owner_b_email).await;
    let store_b = create_store(addr, &owner_b_token, category_store_id, "Toko FIN-07 B").await;

    let staff_email = format!("{prefix}-staff@example.com");
    let (staff_id, staff_token) = register_and_login(addr, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_a, "staff").await;

    // Toko B membuat kategori sendiri.
    let b_create = create_category_body(
        addr,
        &owner_b_token,
        &store_b,
        json!({ "name": "Kategori B", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(b_create.status, 201, "create B: {}", b_create.body);
    let b_category_id = b_create.json()["category"]["id"]
        .as_str()
        .expect("id kategori B")
        .to_owned();

    // Toko A: owner membuat kategori.
    let a_create = create_category_body(
        addr,
        &owner_a_token,
        &store_a,
        json!({ "name": "Kategori A", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(a_create.status, 201, "create A: {}", a_create.body);
    let a_category_id = a_create.json()["category"]["id"]
        .as_str()
        .expect("id kategori A")
        .to_owned();

    // Staff boleh membaca daftar toko sendiri, tetapi semua mutasi -> 403.
    let staff_list = list_categories(addr, &staff_token, &store_a, "");
    assert_eq!(staff_list.status, 200, "staff list: {}", staff_list.body);
    let staff_data = staff_list.json()["data"]
        .as_array()
        .expect("staff data")
        .clone();
    assert!(staff_data.iter().all(|item| item["storeId"] == store_a));
    assert!(!staff_data.iter().any(|item| item["id"] == b_category_id));
    assert!(staff_data.iter().any(|item| item["id"] == a_category_id));
    assert_eq!(category_count(&pool, &store_a).await, 3);

    let staff_create = create_category_body(
        addr,
        &staff_token,
        &store_a,
        json!({ "name": "Staff", "transactionType": "income" }),
    );
    assert_eq!(
        staff_create.status, 403,
        "staff create: {}",
        staff_create.body
    );
    assert_eq!(staff_create.error_code(), "FORBIDDEN");
    let staff_rename = auth_patch(
        addr,
        &staff_token,
        &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}"),
        &json!({ "name": "Diubah Staff" }),
    );
    assert_eq!(
        staff_rename.status, 403,
        "staff rename: {}",
        staff_rename.body
    );
    let staff_deactivate = auth_post_empty(
        addr,
        &staff_token,
        &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}/deactivate"),
    );
    assert_eq!(
        staff_deactivate.status, 403,
        "staff deactivate: {}",
        staff_deactivate.body
    );
    let staff_activate = auth_post_empty(
        addr,
        &staff_token,
        &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}/activate"),
    );
    assert_eq!(
        staff_activate.status, 403,
        "staff activate: {}",
        staff_activate.body
    );
    assert_eq!(category_count(&pool, &store_a).await, 3);
    let a_row: (String, bool) =
        sqlx::query_as("SELECT name, is_active FROM financial_categories WHERE id = $1::uuid")
            .bind(&a_category_id)
            .fetch_one(pool.pool())
            .await
            .expect("row A tidak berubah");
    assert_eq!(a_row.0, "Kategori A");
    assert!(a_row.1);

    // Non-member (owner B -> toko A) -> 404 untuk baca dan mutasi.
    for reply in [
        list_categories(addr, &owner_b_token, &store_a, ""),
        create_category_body(
            addr,
            &owner_b_token,
            &store_a,
            json!({ "name": "Lintas", "transactionType": "income" }),
        ),
        auth_patch(
            addr,
            &owner_b_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}"),
            &json!({ "name": "Lintas" }),
        ),
        auth_post_empty(
            addr,
            &owner_b_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}/deactivate"),
        ),
        auth_post_empty(
            addr,
            &owner_b_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}/activate"),
        ),
    ] {
        assert_eq!(reply.status, 404, "non-member: {}", reply.body);
        assert_eq!(reply.error_code(), "NOT_FOUND");
    }

    // Owner A memakai store A untuk category ID milik toko B -> 404 semua mutasi.
    for reply in [
        auth_patch(
            addr,
            &owner_a_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{b_category_id}"),
            &json!({ "name": "Ambil B" }),
        ),
        auth_post_empty(
            addr,
            &owner_a_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{b_category_id}/deactivate"),
        ),
        auth_post_empty(
            addr,
            &owner_a_token,
            &format!("/api/v1/stores/{store_a}/financial-categories/{b_category_id}/activate"),
        ),
    ] {
        assert_eq!(reply.status, 404, "lintas toko: {}", reply.body);
        assert_eq!(reply.error_code(), "NOT_FOUND");
    }
    let b_row: (String, bool) =
        sqlx::query_as("SELECT name, is_active FROM financial_categories WHERE id = $1::uuid")
            .bind(&b_category_id)
            .fetch_one(pool.pool())
            .await
            .expect("row B tidak berubah");
    assert_eq!(b_row.0, "Kategori B");
    assert!(b_row.1);
    assert_eq!(category_count(&pool, &store_a).await, 3);
    assert_eq!(category_count(&pool, &store_b).await, 3);

    // Validasi create: semuanya 400 tanpa menambah row.
    let before = category_count(&pool, &store_a).await;
    let long_name = "x".repeat(101);
    let invalid_creates = vec![
        json!({ "name": "Income Plus", "transactionType": "income", "expenseType": "variable" }),
        json!({ "name": "Income Plus", "transactionType": "income", "expenseType": "fixed" }),
        json!({ "name": "Expense Kosong", "transactionType": "expense" }),
        json!({ "name": "Expense Null", "transactionType": "expense", "expenseType": null }),
        json!({ "name": "Expense Salah", "transactionType": "expense", "expenseType": "lainnya" }),
        json!({ "name": "Tipe Salah", "transactionType": "transfer" }),
        json!({ "name": "Tanpa Tipe" }),
        json!({ "name": "   ", "transactionType": "income" }),
        json!({ "name": long_name, "transactionType": "income" }),
        json!({ "transactionType": "income" }),
        json!({ "name": "Asing", "transactionType": "income", "storeId": store_b }),
        json!({ "name": "Asing", "transactionType": "income", "id": a_category_id }),
        json!({ "name": "Asing", "transactionType": "income", "isSystem": true }),
        json!({ "name": "Asing", "transactionType": "income", "isActive": false }),
        json!({ "name": "Asing", "transactionType": "income", "isDefault": true }),
        json!({ "name": "Asing", "transactionType": "income", "createdAt": "2027-01-01T00:00:00Z" }),
        json!({ "name": "Asing", "transactionType": "income", "updatedAt": "2027-01-01T00:00:00Z" }),
    ];
    for body in invalid_creates {
        let reply = create_category_body(addr, &owner_a_token, &store_a, body.clone());
        assert_eq!(reply.status, 400, "create {body}: {}", reply.body);
        assert_eq!(reply.error_code(), "VALIDATION_ERROR");
    }
    assert_eq!(category_count(&pool, &store_a).await, before);

    // Validasi rename: nama kosong/panjang/hilang, field klasifikasi/asing ditolak.
    let rename_path = format!("/api/v1/stores/{store_a}/financial-categories/{a_category_id}");
    for body in [
        json!({}),
        json!({ "name": null }),
        json!({ "name": "   " }),
        json!({ "name": long_name }),
        json!({ "name": "Boleh", "transactionType": "income" }),
        json!({ "name": "Boleh", "expenseType": "fixed" }),
        json!({ "name": "Boleh", "isActive": false }),
        json!({ "name": "Boleh", "isSystem": true }),
        json!({ "name": "Boleh", "storeId": store_b }),
        json!({ "name": "Boleh", "lain": "x" }),
    ] {
        let reply = auth_patch(addr, &owner_a_token, &rename_path, &body);
        assert_eq!(reply.status, 400, "rename {body}: {}", reply.body);
    }
    let a_row_after: (String, String, Option<String>) = sqlx::query_as(
        "SELECT name, transaction_type, expense_type \
         FROM financial_categories WHERE id = $1::uuid",
    )
    .bind(&a_category_id)
    .fetch_one(pool.pool())
    .await
    .expect("row A tetap");
    assert_eq!(a_row_after.0, "Kategori A");
    assert_eq!(a_row_after.1, "expense");
    assert_eq!(a_row_after.2.as_deref(), Some("variable"));

    // Nama batas tepat 100 karakter diterima.
    let boundary_name = "a".repeat(100);
    let boundary = create_category_body(
        addr,
        &owner_a_token,
        &store_a,
        json!({ "name": boundary_name, "transactionType": "income" }),
    );
    assert_eq!(boundary.status, 201, "nama 100: {}", boundary.body);

    // Tanpa token -> 401.
    let unauthenticated = request(
        addr,
        "POST",
        &format!("/api/v1/stores/{store_a}/financial-categories"),
        &[],
        None,
    );
    assert_eq!(unauthenticated.status, 401);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn category_lifecycle_integrates_with_fin04_and_fin03a() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (_, token) = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_store_id, "Toko FIN-07 Integrasi").await;

    // Akun default Kas dari provisioning dipakai untuk transaksi manual.
    let account_id: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_accounts WHERE store_id = $1::uuid AND is_default = true",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("akun default Kas");

    // Kategori variable aktif.
    let variable_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Kemasan", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(variable_reply.status, 201);
    let variable_id = variable_reply.json()["category"]["id"]
        .as_str()
        .expect("id variable")
        .to_owned();

    // FIN-04 menerima kategori variable aktif.
    let txn_reply = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-transactions"),
        &json!({
            "transactionType": "expense",
            "expenseType": "variable",
            "categoryId": variable_id,
            "amount": 25000,
            "description": "Beli kemasan",
            "occurredAt": "2027-01-01T10:00:00Z",
            "accountId": account_id,
        }),
    );
    assert_eq!(
        txn_reply.status, 201,
        "transaksi manual: {}",
        txn_reply.body
    );
    let txn_id = txn_reply.json()["transaction"]["id"]
        .as_str()
        .expect("id transaksi")
        .to_owned();

    // Deactivate kategori yang sudah dirujuk transaksi -> row & data historis utuh.
    let deactivate = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{variable_id}/deactivate"),
    );
    assert_eq!(
        deactivate.status, 200,
        "deactivate variable: {}",
        deactivate.body
    );
    let txn_detail = auth_get(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-transactions/{txn_id}"),
    );
    assert_eq!(
        txn_detail.status, 200,
        "detail transaksi: {}",
        txn_detail.body
    );
    assert_eq!(txn_detail.json()["transaction"]["categoryId"], variable_id);
    assert_eq!(txn_detail.json()["transaction"]["amount"], 25000);

    // FIN-04 menolak kategori nonaktif dan kategori fixed untuk manual.
    let inactive_txn = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-transactions"),
        &json!({
            "transactionType": "expense",
            "expenseType": "variable",
            "categoryId": variable_id,
            "amount": 10000,
            "description": "Kategori nonaktif",
            "occurredAt": "2027-01-01T11:00:00Z",
            "accountId": account_id,
        }),
    );
    assert_eq!(
        inactive_txn.status, 400,
        "transaksi nonaktif: {}",
        inactive_txn.body
    );

    // Kategori fixed aktif.
    let fixed_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Sewa", "transactionType": "expense", "expenseType": "fixed" }),
    );
    assert_eq!(fixed_reply.status, 201);
    let fixed_id = fixed_reply.json()["category"]["id"]
        .as_str()
        .expect("id fixed")
        .to_owned();

    // FIN-04 menolak kategori fixed untuk pengeluaran manual variable.
    let fixed_txn = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-transactions"),
        &json!({
            "transactionType": "expense",
            "expenseType": "variable",
            "categoryId": fixed_id,
            "amount": 10000,
            "description": "Salah klasifikasi",
            "occurredAt": "2027-01-01T11:00:00Z",
            "accountId": account_id,
        }),
    );
    assert_eq!(fixed_txn.status, 400, "transaksi fixed: {}", fixed_txn.body);

    // FIN-03A menerima kategori fixed aktif, menolak variable/nonaktif.
    let template_path = format!("/api/v1/stores/{store_id}/fixed-expense-templates");
    let template_reply = auth_post(
        addr,
        &token,
        &template_path,
        &json!({
            "name": "Sewa Toko",
            "estimatedAmount": 500000,
            "expenseCategoryId": fixed_id,
            "cycleStartDate": "2027-01-01",
            "frequency": "monthly",
        }),
    );
    assert_eq!(
        template_reply.status, 201,
        "template fixed: {}",
        template_reply.body
    );
    let template_id = template_reply.json()["id"]
        .as_str()
        .expect("id template")
        .to_owned();

    // Template dengan kategori variable ditolak validasi FIN-03A.
    let variable_template = auth_post(
        addr,
        &token,
        &template_path,
        &json!({
            "name": "Salah Variable",
            "estimatedAmount": 5000,
            "expenseCategoryId": variable_id,
            "cycleStartDate": "2027-01-01",
            "frequency": "monthly",
        }),
    );
    assert_eq!(
        variable_template.status, 400,
        "template variable: {}",
        variable_template.body
    );

    // Deactivate kategori fixed yang sudah dirujuk template -> template tetap ada.
    let deactivate_fixed = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{fixed_id}/deactivate"),
    );
    assert_eq!(
        deactivate_fixed.status, 200,
        "deactivate fixed: {}",
        deactivate_fixed.body
    );
    let template_detail = auth_get(addr, &token, &format!("{template_path}/{template_id}"));
    assert_eq!(
        template_detail.status, 200,
        "detail template: {}",
        template_detail.body
    );
    assert_eq!(template_detail.json()["expenseCategoryId"], fixed_id);

    // Template baru dengan kategori fixed nonaktif ditolak.
    let inactive_template = auth_post(
        addr,
        &token,
        &template_path,
        &json!({
            "name": "Template Nonaktif",
            "estimatedAmount": 500000,
            "expenseCategoryId": fixed_id,
            "cycleStartDate": "2027-02-01",
            "frequency": "monthly",
        }),
    );
    assert_eq!(
        inactive_template.status, 400,
        "template nonaktif: {}",
        inactive_template.body
    );

    // Aktivasi kembali memakai ID yang sama dan transaksi/template bisa dibuat lagi.
    let activate = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{fixed_id}/activate"),
    );
    assert_eq!(activate.status, 200);
    assert_eq!(activate.json()["category"]["id"], fixed_id);
    assert_eq!(activate.json()["category"]["isActive"], true);

    let reactivated_template = auth_post(
        addr,
        &token,
        &template_path,
        &json!({
            "name": "Sewa Toko 2",
            "estimatedAmount": 500000,
            "expenseCategoryId": fixed_id,
            "cycleStartDate": "2027-02-01",
            "frequency": "monthly",
        }),
    );
    assert_eq!(
        reactivated_template.status, 201,
        "template aktif lagi: {}",
        reactivated_template.body
    );

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_rename_and_db_failure_rollback() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (_, token) = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_store_id, "Toko FIN-07 Konkuren").await;

    let create_reply = create_category_body(
        addr,
        &token,
        &store_id,
        json!({ "name": "Awal", "transactionType": "expense", "expenseType": "variable" }),
    );
    assert_eq!(create_reply.status, 201);
    let category_id_value = create_reply.json()["category"]["id"]
        .as_str()
        .expect("id kategori")
        .to_owned();
    let rename_path = format!("/api/v1/stores/{store_id}/financial-categories/{category_id_value}");

    // Kegagalan DB saat update: trigger sementara memaksa exception -> 500,
    // tidak ada perubahan parsial (nama tetap "Awal").
    let suffix = store_id.replace('-', "");
    let function_name = format!("fin07_fail_update_{suffix}");
    let trigger_name = format!("fin07_fail_update_trg_{suffix}");
    sqlx::query(&format!(
        "CREATE FUNCTION {function_name}() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.id = '{category_id_value}'::uuid THEN
                 RAISE EXCEPTION 'forced category update failure';
             END IF;
             RETURN NEW;
         END;
         $$"
    ))
    .execute(pool.pool())
    .await
    .expect("buat fungsi trigger kegagalan");
    sqlx::query(&format!(
        "CREATE TRIGGER {trigger_name}
         BEFORE UPDATE ON financial_categories
         FOR EACH ROW EXECUTE FUNCTION {function_name}()"
    ))
    .execute(pool.pool())
    .await
    .expect("buat trigger kegagalan");

    let failed_rename = auth_patch(
        addr,
        &token,
        &rename_path,
        &json!({ "name": "Gagal Total" }),
    );
    assert_eq!(
        failed_rename.status, 500,
        "rename gagal: {}",
        failed_rename.body
    );
    assert_eq!(failed_rename.error_code(), "INTERNAL_ERROR");

    let failed_deactivate = auth_post_empty(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories/{category_id_value}/deactivate"),
    );
    assert_eq!(
        failed_deactivate.status, 500,
        "deactivate gagal: {}",
        failed_deactivate.body
    );

    let row_after_failure: (String, bool) =
        sqlx::query_as("SELECT name, is_active FROM financial_categories WHERE id = $1::uuid")
            .bind(&category_id_value)
            .fetch_one(pool.pool())
            .await
            .expect("row setelah kegagalan");
    assert_eq!(row_after_failure.0, "Awal");
    assert!(row_after_failure.1);

    sqlx::query(&format!(
        "DROP TRIGGER {trigger_name} ON financial_categories"
    ))
    .execute(pool.pool())
    .await
    .expect("hapus trigger kegagalan");
    sqlx::query(&format!("DROP FUNCTION {function_name}()"))
        .execute(pool.pool())
        .await
        .expect("hapus fungsi kegagalan");

    // Dua rename bersamaan diserialkan row lock; keduanya sukses dan state
    // akhir mencerminkan salah satu respons.
    let names = ["Paralel Satu", "Paralel Dua"];
    let handles: Vec<_> = names
        .iter()
        .map(|name| {
            let path = rename_path.clone();
            let token = token.clone();
            let name = (*name).to_owned();
            thread::spawn(move || {
                let reply = auth_patch(addr, &token, &path, &json!({ "name": name }));
                assert_eq!(reply.status, 200, "rename paralel: {}", reply.body);
                reply.json()["category"]["name"]
                    .as_str()
                    .expect("nama hasil")
                    .to_owned()
            })
        })
        .collect();
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.join().expect("thread rename selesai"));
    }
    let list_reply = list_categories(addr, &token, &store_id, "isActive=true");
    assert_eq!(list_reply.status, 200);
    let final_name = list_reply.json()["data"]
        .as_array()
        .expect("data akhir")
        .iter()
        .find(|item| item["id"] == category_id_value)
        .expect("kategori akhir")["name"]
        .as_str()
        .expect("nama akhir")
        .to_owned();
    assert!(
        results.contains(&final_name),
        "nama akhir {final_name} harus salah satu dari {results:?}"
    );

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}
