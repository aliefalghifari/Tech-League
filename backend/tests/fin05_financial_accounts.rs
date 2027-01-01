//! Integration test FIN-05 melalui router Axum aktif dan PostgreSQL nyata:
//! daftar dan pembuatan akun finansial toko, validasi, otorisasi owner/staff,
//! isolasi tenant, default/audit field, serta konkurensi create.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0009` atau lebih baru.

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
    format!("fin05-{tag}-{}-{nanos}-{counter}", std::process::id())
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
    let (database_url, cert_path) = common::optional_test_database_tls("fin05_financial_accounts")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin05_financial_accounts",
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
         WHERE version = '0009_financial_order_income_defaults.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0009");
    assert!(
        migration_applied.is_some(),
        "migrasi 0009 belum diterapkan; jalankan `cargo run --bin migrate` pada database test"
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

async fn account_count(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM financial_accounts WHERE store_id = $1::uuid")
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("hitung akun toko")
}

async fn cleanup_store(pool: &SqlxPool, store_id: &str) {
    for statement in [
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_creates_accounts_with_defaults_and_filter_works() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let (_, token) = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_id, "Toko FIN-05 A").await;

    let default_id: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_accounts \
         WHERE store_id = $1::uuid AND is_default = true",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("akun default Kas FIN-02");
    let default_before: (String, String, bool) = sqlx::query_as(
        "SELECT name, account_type, is_active FROM financial_accounts WHERE id = $1::uuid",
    )
    .bind(&default_id)
    .fetch_one(pool.pool())
    .await
    .expect("row akun default");
    assert_eq!(default_before.0, "Kas");
    assert_eq!(default_before.1, "cash");

    // 1) cash: openingBalance default 0, openingBalanceAt default terisi.
    let cash_reply = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts"),
        &json!({ "name": "  Kas Kecil  ", "accountType": "cash" }),
    );
    assert_eq!(cash_reply.status, 201, "create cash: {}", cash_reply.body);
    let cash = cash_reply.json()["account"].clone();
    assert_eq!(cash["name"], "Kas Kecil");
    assert_eq!(cash["accountType"], "cash");
    assert_eq!(cash["openingBalance"], 0);
    assert!(
        !cash["openingBalanceAt"]
            .as_str()
            .expect("openingBalanceAt")
            .is_empty()
    );
    assert_eq!(cash["isActive"], true);
    assert_eq!(cash["isDefault"], false);
    assert_eq!(cash["storeId"], store_id);
    assert!(cash["id"].as_str().is_some_and(|id| !id.is_empty()));
    assert!(
        cash["createdAt"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    assert!(
        cash["updatedAt"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    let cash_id = cash["id"].as_str().expect("id akun cash").to_owned();

    // 2) bank: nilai eksplisit dipertahankan dan tersimpan di kolom account_type.
    let explicit_at = "2026-12-31T17:30:00Z";
    let bank_reply = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts"),
        &json!({
            "name": "Rekening Operasional",
            "accountType": "bank",
            "openingBalance": 150000,
            "openingBalanceAt": explicit_at,
        }),
    );
    assert_eq!(bank_reply.status, 201, "create bank: {}", bank_reply.body);
    let bank = bank_reply.json()["account"].clone();
    assert_eq!(bank["name"], "Rekening Operasional");
    assert_eq!(bank["accountType"], "bank");
    assert_eq!(bank["openingBalance"], 150000);
    assert_eq!(bank["openingBalanceAt"], explicit_at);
    assert_eq!(bank["isActive"], true);
    assert_eq!(bank["isDefault"], false);
    let bank_id = bank["id"].as_str().expect("id akun bank").to_owned();

    // 3) ewallet.
    let ewallet_reply = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts"),
        &json!({
            "name": "Dompet Digital",
            "accountType": "ewallet",
            "openingBalance": 5000,
        }),
    );
    assert_eq!(
        ewallet_reply.status, 201,
        "create ewallet: {}",
        ewallet_reply.body
    );
    let ewallet = ewallet_reply.json()["account"].clone();
    assert_eq!(ewallet["accountType"], "ewallet");
    assert_eq!(ewallet["openingBalance"], 5000);
    assert_eq!(ewallet["isActive"], true);
    assert_eq!(ewallet["isDefault"], false);
    let ewallet_id = ewallet["id"].as_str().expect("id akun ewallet").to_owned();

    // Cocokkan row DB dengan response untuk ketiga akun.
    for (id, expected_name, expected_type, expected_balance, expected_default) in [
        (cash_id.as_str(), "Kas Kecil", "cash", 0_i64, false),
        (
            bank_id.as_str(),
            "Rekening Operasional",
            "bank",
            150000_i64,
            false,
        ),
        (
            ewallet_id.as_str(),
            "Dompet Digital",
            "ewallet",
            5000_i64,
            false,
        ),
    ] {
        let row: (String, String, String, i64, bool, bool) = sqlx::query_as(
            "SELECT store_id::text, name, account_type, opening_balance, is_active, is_default \
             FROM financial_accounts WHERE id = $1::uuid AND store_id = $2::uuid",
        )
        .bind(id)
        .bind(&store_id)
        .fetch_one(pool.pool())
        .await
        .expect("row akun tersimpan");
        assert_eq!(row.0, store_id);
        assert_eq!(row.1, expected_name);
        assert_eq!(row.2, expected_type);
        assert_eq!(row.3, expected_balance);
        assert!(row.4);
        assert_eq!(row.5, expected_default);
    }

    // Default FIN-02 tetap utuh dan hanya satu akun default.
    let default_after: (String, String, bool, bool) = sqlx::query_as(
        "SELECT name, account_type, is_active, is_default \
         FROM financial_accounts WHERE id = $1::uuid",
    )
    .bind(&default_id)
    .fetch_one(pool.pool())
    .await
    .expect("row default setelah create");
    assert_eq!(default_after.0, "Kas");
    assert_eq!(default_after.1, "cash");
    assert!(default_after.2);
    assert!(default_after.3);
    let default_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM financial_accounts \
         WHERE store_id = $1::uuid AND is_default = true",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung default");
    assert_eq!(default_count, 1);

    // GET semua akun, urut created_at ASC lalu id; hanya milik toko sendiri.
    let list_reply = auth_get(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts"),
    );
    assert_eq!(list_reply.status, 200, "list: {}", list_reply.body);
    let list = list_reply.json();
    let data = list["data"].as_array().expect("array data");
    assert_eq!(data.len(), 4);
    assert_eq!(data[0]["id"], default_id);
    let ids: Vec<&str> = data
        .iter()
        .map(|account| account["id"].as_str().expect("id akun"))
        .collect();
    for id in [cash_id.as_str(), bank_id.as_str(), ewallet_id.as_str()] {
        assert!(ids.contains(&id), "akun {id} harus muncul dalam daftar");
    }
    let default_listed = data
        .iter()
        .find(|account| account["id"] == default_id)
        .expect("akun default muncul");
    assert_eq!(default_listed["isDefault"], true);

    // Filter isActive bekerja di SQL.
    let deactivated = data
        .iter()
        .find(|account| account["id"] == cash_id)
        .expect("akun cash pada daftar")
        .clone();
    sqlx::query("UPDATE financial_accounts SET is_active = false WHERE id = $1::uuid")
        .bind(&cash_id)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan akun uji");
    let active_reply = auth_get(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts?isActive=true"),
    );
    assert_eq!(active_reply.status, 200);
    let active = active_reply.json();
    let active_data = active["data"].as_array().expect("data aktif");
    assert_eq!(active_data.len(), 3);
    assert!(!active_data.iter().any(|account| account["id"] == cash_id));
    assert!(
        active_data
            .iter()
            .all(|account| account["isActive"] == true)
    );

    let inactive_reply = auth_get(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-accounts?isActive=false"),
    );
    assert_eq!(inactive_reply.status, 200);
    let inactive = inactive_reply.json();
    let inactive_data = inactive["data"].as_array().expect("data nonaktif");
    assert_eq!(inactive_data.len(), 1);
    assert_eq!(inactive_data[0]["id"], cash_id);
    assert_eq!(inactive_data[0]["isActive"], false);
    assert_eq!(deactivated["isActive"], true);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorization_tenant_isolation_and_validation_hold() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_id = category_id(&pool).await;

    let owner_a_email = format!("{prefix}-ownera@example.com");
    let (_, owner_a_token) = register_and_login(addr, &owner_a_email).await;
    let store_a = create_store(addr, &owner_a_token, category_id, "Toko FIN-05 A").await;

    let owner_b_email = format!("{prefix}-ownerb@example.com");
    let (_, owner_b_token) = register_and_login(addr, &owner_b_email).await;
    let store_b = create_store(addr, &owner_b_token, category_id, "Toko FIN-05 B").await;

    let staff_email = format!("{prefix}-staff@example.com");
    let (staff_id, staff_token) = register_and_login(addr, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_a, "staff").await;

    // Toko B membuat akunnya sendiri.
    let b_reply = auth_post(
        addr,
        &owner_b_token,
        &format!("/api/v1/stores/{store_b}/financial-accounts"),
        &json!({ "name": "Akun Toko B", "accountType": "bank", "openingBalance": 777 }),
    );
    assert_eq!(b_reply.status, 201, "create toko B: {}", b_reply.body);
    let b_account_id = b_reply.json()["account"]["id"]
        .as_str()
        .expect("id akun toko B")
        .to_owned();
    assert_eq!(account_count(&pool, &store_a).await, 1);
    assert_eq!(account_count(&pool, &store_b).await, 2);

    // Owner A melihat hanya akun toko A (default Kas), tidak pernah akun toko B.
    let list_a = auth_get(
        addr,
        &owner_a_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
    );
    assert_eq!(list_a.status, 200);
    let list_a_body = list_a.json();
    let data_a = list_a_body["data"].as_array().expect("data toko A");
    assert_eq!(data_a.len(), 1);
    assert_eq!(data_a[0]["name"], "Kas");
    assert!(!data_a.iter().any(|account| account["id"] == b_account_id));

    // Staff boleh membaca daftar, tetapi tidak boleh membuat akun.
    let staff_list = auth_get(
        addr,
        &staff_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
    );
    assert_eq!(staff_list.status, 200, "staff list: {}", staff_list.body);
    assert_eq!(
        staff_list.json()["data"]
            .as_array()
            .expect("staff data")
            .len(),
        1
    );
    let staff_create = auth_post(
        addr,
        &staff_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
        &json!({ "name": "Tidak Boleh", "accountType": "cash" }),
    );
    assert_eq!(
        staff_create.status, 403,
        "staff create: {}",
        staff_create.body
    );
    assert_eq!(staff_create.error_code(), "FORBIDDEN");
    assert_eq!(account_count(&pool, &store_a).await, 1);

    // Non-member (owner B ke toko A) -> 404 untuk list dan create.
    let cross_list = auth_get(
        addr,
        &owner_b_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
    );
    assert_eq!(cross_list.status, 404, "cross list: {}", cross_list.body);
    assert_eq!(cross_list.error_code(), "NOT_FOUND");
    let cross_create = auth_post(
        addr,
        &owner_b_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
        &json!({ "name": "Lintas Toko", "accountType": "cash" }),
    );
    assert_eq!(
        cross_create.status, 404,
        "cross create: {}",
        cross_create.body
    );
    assert_eq!(account_count(&pool, &store_a).await, 1);
    assert_eq!(account_count(&pool, &store_b).await, 2);

    // Tanpa token -> 401.
    let unauthenticated = request(
        addr,
        "GET",
        &format!("/api/v1/stores/{store_a}/financial-accounts"),
        &[],
        None,
    );
    assert_eq!(unauthenticated.status, 401);

    // Validasi input: semuanya 400 VALIDATION_ERROR tanpa menambah row.
    let endpoint = format!("/api/v1/stores/{store_a}/financial-accounts");
    let invalid_bodies = vec![
        json!({ "name": "QRIS", "accountType": "qris" }),
        json!({ "name": "Salah", "accountType": "Transfer Bank" }),
        json!({ "name": "Negatif", "accountType": "cash", "openingBalance": -1 }),
        json!({ "name": "Desimal", "accountType": "cash", "openingBalance": 10.5 }),
        json!({ "name": "   ", "accountType": "cash" }),
        json!({ "name": "x".repeat(101), "accountType": "cash" }),
        json!({
            "name": "Waktu Salah",
            "accountType": "cash",
            "openingBalanceAt": "2027-13-01T00:00:00Z",
        }),
        json!({
            "name": "Waktu Tanpa Zona",
            "accountType": "cash",
            "openingBalanceAt": "2027-01-01T00:00:00",
        }),
        json!({
            "name": "Field Terlarang",
            "accountType": "cash",
            "isDefault": true,
        }),
        json!({
            "name": "Field Terlarang 2",
            "accountType": "cash",
            "isActive": false,
        }),
        json!({
            "name": "Field Terlarang 3",
            "accountType": "cash",
            "storeId": store_b,
        }),
        json!({ "accountType": "cash" }),
        json!({ "name": "Tanpa Jenis" }),
    ];
    for body in invalid_bodies {
        let reply = auth_post(addr, &owner_a_token, &endpoint, &body);
        assert_eq!(
            reply.status, 400,
            "body invalid harus 400: body={} reply={}",
            body, reply.body
        );
        assert_eq!(reply.error_code(), "VALIDATION_ERROR");
        assert_eq!(account_count(&pool, &store_a).await, 1);
    }

    // UUID path invalid dan query isActive invalid -> 400.
    let bad_path = auth_get(
        addr,
        &owner_a_token,
        "/api/v1/stores/not-a-uuid/financial-accounts",
    );
    assert_eq!(bad_path.status, 400);
    assert_eq!(bad_path.error_code(), "VALIDATION_ERROR");
    let bad_query = auth_get(
        addr,
        &owner_a_token,
        &format!("/api/v1/stores/{store_a}/financial-accounts?isActive=mungkin"),
    );
    assert_eq!(bad_query.status, 400);
    assert_eq!(bad_query.error_code(), "VALIDATION_ERROR");

    // Batas nama 100 karakter valid dan tersimpan ter-trim.
    let boundary_name = "n".repeat(100);
    let boundary = auth_post(
        addr,
        &owner_a_token,
        &endpoint,
        &json!({ "name": format!("  {boundary_name}  "), "accountType": "ewallet" }),
    );
    assert_eq!(boundary.status, 201, "batas nama: {}", boundary.body);
    assert_eq!(boundary.json()["account"]["name"], boundary_name);
    assert_eq!(account_count(&pool, &store_a).await, 2);
    // Toko B tetap tidak berubah.
    assert_eq!(account_count(&pool, &store_b).await, 2);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_creates_produce_distinct_accounts() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_id = category_id(&pool).await;
    let email = format!("{prefix}-concurrent@example.com");
    let (_, token) = register_and_login(addr, &email).await;
    let store_id = create_store(addr, &token, category_id, "Toko FIN-05 C").await;
    let endpoint = format!("/api/v1/stores/{store_id}/financial-accounts");

    let token_a = token.clone();
    let token_b = token.clone();
    let endpoint_a = endpoint.clone();
    let endpoint_b = endpoint.clone();
    let handle_a = thread::spawn(move || {
        auth_post(
            addr,
            &token_a,
            &endpoint_a,
            &json!({ "name": "Bersamaan A", "accountType": "cash" }),
        )
    });
    let handle_b = thread::spawn(move || {
        auth_post(
            addr,
            &token_b,
            &endpoint_b,
            &json!({ "name": "Bersamaan B", "accountType": "bank" }),
        )
    });
    let reply_a = handle_a.join().expect("thread A");
    let reply_b = handle_b.join().expect("thread B");
    assert_eq!(reply_a.status, 201, "create A: {}", reply_a.body);
    assert_eq!(reply_b.status, 201, "create B: {}", reply_b.body);
    let id_a = reply_a.json()["account"]["id"]
        .as_str()
        .expect("id A")
        .to_owned();
    let id_b = reply_b.json()["account"]["id"]
        .as_str()
        .expect("id B")
        .to_owned();
    assert_ne!(id_a, id_b);
    assert_eq!(account_count(&pool, &store_id).await, 3);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}
