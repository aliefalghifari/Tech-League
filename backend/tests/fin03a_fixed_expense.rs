//! Integration test FIN-03A melalui router Axum aktif dan PostgreSQL nyata:
//! recurrence/reminder generation, overdue dan timezone pengguna, lifecycle
//! template, konfirmasi pembayaran yang atomik ke fondasi FIN-01/FIN-02, serta
//! otorisasi owner/staff dan tenant isolation.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0011`.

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
const JAKARTA: &str = "Asia/Jakarta";

static PREFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = PREFIX_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("fin03a-{tag}-{}-{nanos}-{counter}", std::process::id())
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
    let (database_url, cert_path) = common::optional_test_database_tls("fin03a_fixed_expense")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin03a_fixed_expense",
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

async fn local_today(pool: &SqlxPool, timezone: &str) -> String {
    sqlx::query_scalar("SELECT ((now() AT TIME ZONE $1::text)::date)::text")
        .bind(timezone)
        .fetch_one(pool.pool())
        .await
        .expect("tanggal lokal pengguna uji")
}

async fn shift_date(pool: &SqlxPool, base: &str, days: i32) -> String {
    sqlx::query_scalar("SELECT ($1::date + $2::integer)::text")
        .bind(base)
        .bind(days)
        .fetch_one(pool.pool())
        .await
        .expect("geser tanggal uji")
}

async fn create_template(addr: SocketAddr, token: &str, store_id: &str, payload: &Value) -> Reply {
    auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates"),
        payload,
    )
}

async fn patch_template(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    template_id: &str,
    payload: &Value,
) -> Reply {
    auth_patch(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{template_id}"),
        payload,
    )
}

fn template_payload(
    name: &str,
    amount: i64,
    category_id: &str,
    anchor: &str,
    frequency: &str,
) -> Value {
    json!({
        "name": name,
        "estimatedAmount": amount,
        "expenseCategoryId": category_id,
        "cycleStartDate": anchor,
        "frequency": frequency,
    })
}

async fn create_template_ok(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    name: &str,
    amount: i64,
    category_id: &str,
    anchor: &str,
    frequency: &str,
) -> String {
    let reply = create_template(
        addr,
        token,
        store_id,
        &template_payload(name, amount, category_id, anchor, frequency),
    )
    .await;
    assert_eq!(
        reply.status, 201,
        "create template {name}: body={}",
        reply.body
    );
    reply.json()["id"].as_str().expect("template id").to_owned()
}

async fn list_reminders(addr: SocketAddr, token: &str, store_id: &str) -> Reply {
    auth_get(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders"),
    )
}

async fn get_reminder(addr: SocketAddr, token: &str, store_id: &str, reminder_id: &str) -> Reply {
    auth_get(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}"),
    )
}

async fn confirm_reminder(
    addr: SocketAddr,
    token: &str,
    store_id: &str,
    reminder_id: &str,
    payload: &Value,
) -> Reply {
    auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}/confirm"),
        payload,
    )
}

fn confirm_payload(
    amount: i64,
    transaction_date: &str,
    description: &str,
    account_id: &str,
) -> Value {
    json!({
        "actualAmount": amount,
        "transactionDate": transaction_date,
        "description": description,
        "accountId": account_id,
    })
}

async fn reminder_rows(pool: &SqlxPool, template_id: &str) -> Vec<(String, String, String, i64)> {
    sqlx::query_as(
        "SELECT due_date::text, status, snapshot_name, snapshot_estimated_amount \
         FROM fixed_expense_reminders \
         WHERE template_id = $1::uuid \
         ORDER BY due_date",
    )
    .bind(template_id)
    .fetch_all(pool.pool())
    .await
    .expect("baca reminder template uji")
}

async fn count_transactions(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions WHERE store_id = $1::uuid",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung transaksi")
}

async fn count_cash_movements(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_cash_movements WHERE store_id = $1::uuid",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung cash movement")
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

fn spawn_list_reminder_request(
    addr: SocketAddr,
    token: String,
    store_id: String,
    barrier: Arc<Barrier>,
) -> thread::JoinHandle<(u16, String)> {
    thread::spawn(move || {
        barrier.wait();
        let reply = auth_get(
            addr,
            &token,
            &format!("/api/v1/stores/{store_id}/fixed-expense-reminders"),
        );
        (reply.status, reply.body)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn template_validation_authorization_and_tenant_isolation() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;

    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let outsider_email = format!("{prefix}-outsider@example.com");
    let owner_b_email = format!("{prefix}-owner-b@example.com");
    assert_eq!(register(server.addr, "Owner A", &owner_email).status, 201);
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

    let fixed_active =
        seed_category(&pool, &store_a, "Sewa Toko", "expense", Some("fixed"), true).await;
    let fixed_inactive = seed_category(
        &pool,
        &store_a,
        "Sewa Lama",
        "expense",
        Some("fixed"),
        false,
    )
    .await;
    let variable = seed_category(
        &pool,
        &store_a,
        "Listrik",
        "expense",
        Some("variable"),
        true,
    )
    .await;
    let income = seed_category(&pool, &store_a, "Pendapatan Lain", "income", None, true).await;
    let category_b = seed_category(
        &pool,
        &store_b,
        "Sewa Toko B",
        "expense",
        Some("fixed"),
        true,
    )
    .await;
    let default_account_a: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_accounts WHERE store_id = $1::uuid LIMIT 1",
    )
    .bind(&store_a)
    .fetch_one(pool.pool())
    .await
    .expect("akun default toko A");

    let today = local_today(&pool, JAKARTA).await;

    // Tanpa token -> 401.
    for path in [
        format!("/api/v1/stores/{store_a}/fixed-expense-templates"),
        format!("/api/v1/stores/{store_a}/fixed-expense-reminders"),
    ] {
        let reply = request(server.addr, "GET", &path, &[], None);
        assert_eq!(reply.status, 401, "GET {path}: body={}", reply.body);
    }

    // Validasi path storeId.
    let invalid_uuid = auth_get(
        server.addr,
        &owner,
        "/api/v1/stores/bukan-uuid/fixed-expense-templates",
    );
    assert_eq!(invalid_uuid.status, 400, "body={}", invalid_uuid.body);
    assert_eq!(invalid_uuid.json()["error"]["code"], "VALIDATION_ERROR");

    // Kategori selain expense/fixed, tidak aktif, atau dari toko lain ditolak.
    for (label, category_id) in [
        ("income", &income),
        ("variable", &variable),
        ("inactive fixed", &fixed_inactive),
        ("kategori toko B", &category_b),
        (
            "kategori tidak ada",
            &"00000000-0000-4000-8000-000000000999".to_owned(),
        ),
    ] {
        let reply = create_template(
            server.addr,
            &staff,
            &store_a,
            &template_payload("Salah", 100_000, category_id, &today, "monthly"),
        )
        .await;
        assert_eq!(reply.status, 400, "{label}: body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "VALIDATION_ERROR");
    }

    for (label, payload) in [
        (
            "nominal nol",
            template_payload("Nol", 0, &fixed_active, &today, "monthly"),
        ),
        (
            "frekuensi salah",
            template_payload("Harian", 100_000, &fixed_active, &today, "daily"),
        ),
        (
            "tanggal tidak valid",
            template_payload("Tanggal", 100_000, &fixed_active, "2026-02-30", "monthly"),
        ),
        (
            "nama kosong",
            template_payload("   ", 100_000, &fixed_active, &today, "monthly"),
        ),
    ] {
        let reply = create_template(server.addr, &staff, &store_a, &payload).await;
        assert_eq!(reply.status, 400, "{label}: body={}", reply.body);
    }

    // Manipulasi storeId di body ditolak oleh deny_unknown_fields.
    let mut manipulated =
        template_payload("Sewa Toko", 1_500_000, &fixed_active, &today, "monthly");
    manipulated["storeId"] = json!(store_b);
    let rejected = create_template(server.addr, &staff, &store_a, &manipulated).await;
    assert_eq!(rejected.status, 400, "body={}", rejected.body);
    assert_eq!(rejected.json()["error"]["code"], "VALIDATION_ERROR");

    // Staff dapat membuat template; owner dapat membaca daftar/detail.
    let created = create_template(
        server.addr,
        &staff,
        &store_a,
        &template_payload("Sewa Toko", 1_500_000, &fixed_active, &today, "monthly"),
    )
    .await;
    assert_eq!(created.status, 201, "body={}", created.body);
    let created_json = created.json();
    let template_id = created_json["id"].as_str().expect("template id").to_owned();
    assert_eq!(created_json["storeId"], store_a);
    assert_eq!(created_json["name"], "Sewa Toko");
    assert_eq!(created_json["estimatedAmount"], 1_500_000);
    assert_eq!(created_json["expenseCategoryId"], fixed_active);
    assert_eq!(created_json["cycleStartDate"], today);
    assert_eq!(created_json["frequency"], "monthly");
    assert_eq!(created_json["isActive"], true);

    let list_owner = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/fixed-expense-templates"),
    );
    assert_eq!(list_owner.status, 200, "body={}", list_owner.body);
    assert_eq!(
        list_owner.json()["data"].as_array().expect("array").len(),
        1
    );
    let detail_owner = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_a}/fixed-expense-templates/{template_id}"),
    );
    assert_eq!(detail_owner.status, 200, "body={}", detail_owner.body);
    assert_eq!(detail_owner.json()["id"], template_id);

    // Staff dapat mengubah template; perubahan tanggal ke H-7 membuat reminder.
    let patched = patch_template(
        server.addr,
        &staff,
        &store_a,
        &template_id,
        &json!({
            "name": "Sewa Baru",
            "estimatedAmount": 1_600_000,
            "cycleStartDate": shift_date(&pool, &today, 7).await,
            "frequency": "monthly",
        }),
    )
    .await;
    assert_eq!(patched.status, 200, "body={}", patched.body);
    let patched_json = patched.json();
    assert_eq!(patched_json["name"], "Sewa Baru");
    assert_eq!(patched_json["estimatedAmount"], 1_600_000);

    let rejected_null = patch_template(
        server.addr,
        &staff,
        &store_a,
        &template_id,
        &json!({ "name": null }),
    )
    .await;
    assert_eq!(rejected_null.status, 400, "body={}", rejected_null.body);

    let reminders = list_reminders(server.addr, &staff, &store_a).await;
    assert_eq!(reminders.status, 200, "body={}", reminders.body);
    let reminders_json = reminders.json();
    assert_eq!(reminders_json["data"].as_array().expect("array").len(), 1);
    assert_eq!(
        reminders_json["data"][0]["dueDate"],
        shift_date(&pool, &today, 7).await
    );
    assert_eq!(reminders_json["data"][0]["snapshotName"], "Sewa Baru");
    assert_eq!(
        reminders_json["data"][0]["snapshotEstimatedAmount"],
        1_600_000
    );
    let reminder_id = reminders_json["data"][0]["id"]
        .as_str()
        .expect("reminder id")
        .to_owned();

    // Staff menonaktifkan, owner mengaktifkan kembali.
    let deactivate_path =
        format!("/api/v1/stores/{store_a}/fixed-expense-templates/{template_id}/deactivate");
    let deactivated = auth_post(server.addr, &staff, &deactivate_path, &json!({}));
    assert_eq!(deactivated.status, 200, "body={}", deactivated.body);
    assert_eq!(deactivated.json()["isActive"], false);
    let activate_path =
        format!("/api/v1/stores/{store_a}/fixed-expense-templates/{template_id}/activate");
    let activated = auth_post(server.addr, &owner, &activate_path, &json!({}));
    assert_eq!(activated.status, 200, "body={}", activated.body);
    assert_eq!(activated.json()["isActive"], true);

    // Non-member dan lintas toko ditolak 404 pada seluruh operasi.
    for (label, token) in [("outsider", &outsider), ("owner B", &owner_b)] {
        let template_base = format!("/api/v1/stores/{store_a}/fixed-expense-templates");
        let cases = [
            ("GET", template_base.clone(), None),
            (
                "POST",
                template_base.clone(),
                Some(template_payload(
                    "Ilegal",
                    100_000,
                    &fixed_active,
                    &today,
                    "monthly",
                )),
            ),
            ("GET", format!("{template_base}/{template_id}"), None),
            (
                "PATCH",
                format!("{template_base}/{template_id}"),
                Some(json!({ "name": "Ilegal" })),
            ),
            (
                "POST",
                format!("{template_base}/{template_id}/activate"),
                Some(json!({})),
            ),
            (
                "POST",
                format!("{template_base}/{template_id}/deactivate"),
                Some(json!({})),
            ),
            (
                "GET",
                format!("/api/v1/stores/{store_a}/fixed-expense-reminders"),
                None,
            ),
            (
                "GET",
                format!("/api/v1/stores/{store_a}/fixed-expense-reminders/{reminder_id}"),
                None,
            ),
            (
                "POST",
                format!("/api/v1/stores/{store_a}/fixed-expense-reminders/{reminder_id}/confirm"),
                Some(confirm_payload(
                    1_500_000,
                    &today,
                    "Tidak boleh",
                    &default_account_a,
                )),
            ),
        ];
        for (method, path, body) in cases {
            let auth = bearer(token);
            let reply = request(
                server.addr,
                method,
                &path,
                &[("Authorization", &auth)],
                body.as_ref(),
            );
            assert_eq!(
                reply.status, 404,
                "{label} {method} {path}: body={}",
                reply.body
            );
            assert_eq!(reply.json()["error"]["code"], "NOT_FOUND");
        }
    }

    // Template/reminder toko A tidak dapat diakses lewat store B milik owner B.
    let cross_template = auth_get(
        server.addr,
        &owner_b,
        &format!("/api/v1/stores/{store_b}/fixed-expense-templates/{template_id}"),
    );
    assert_eq!(cross_template.status, 404, "body={}", cross_template.body);
    let cross_reminder = get_reminder(server.addr, &owner_b, &store_b, &reminder_id).await;
    assert_eq!(cross_reminder.status, 404, "body={}", cross_reminder.body);
    let cross_confirm = confirm_reminder(
        server.addr,
        &owner_b,
        &store_b,
        &reminder_id,
        &confirm_payload(1_000, &today, "Lintas toko", &default_account_a),
    )
    .await;
    assert_eq!(cross_confirm.status, 404, "body={}", cross_confirm.body);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reminder_generation_lifecycle_and_concurrent_safety() {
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
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;
    let fixed = seed_category(&pool, &store_id, "Sewa", "expense", Some("fixed"), true).await;

    let today = local_today(&pool, JAKARTA).await;
    let d = |offset: i32| shift_date(&pool, &today, offset);
    let minus_21 = d(-21).await;
    let minus_1 = d(-1).await;
    let plus_7 = d(7).await;
    let plus_8 = d(8).await;

    let future_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Future Lama",
        100_000,
        &fixed,
        &plus_8,
        "weekly",
    )
    .await;
    let h7_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "H7",
        200_000,
        &fixed,
        &plus_7,
        "monthly",
    )
    .await;
    let today_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Today",
        300_000,
        &fixed,
        &today,
        "monthly",
    )
    .await;
    let overdue_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Overdue",
        400_000,
        &fixed,
        &minus_1,
        "monthly",
    )
    .await;
    let catchup_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Catchup",
        500_000,
        &fixed,
        &minus_21,
        "weekly",
    )
    .await;

    let listed = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(listed.status, 200, "body={}", listed.body);
    let listed_json = listed.json();
    assert_eq!(listed_json["meta"]["today"], today);
    assert_eq!(listed_json["meta"]["timezone"], JAKARTA);
    assert_eq!(listed_json["meta"]["total"], 8);

    assert!(reminder_rows(&pool, &future_tpl).await.is_empty());
    assert_eq!(
        reminder_rows(&pool, &h7_tpl).await,
        vec![(
            plus_7.clone(),
            "pending".to_owned(),
            "H7".to_owned(),
            200_000
        )]
    );
    assert_eq!(
        reminder_rows(&pool, &today_tpl).await,
        vec![(
            today.clone(),
            "pending".to_owned(),
            "Today".to_owned(),
            300_000
        )]
    );
    assert_eq!(
        reminder_rows(&pool, &overdue_tpl).await,
        vec![(
            minus_1.clone(),
            "overdue".to_owned(),
            "Overdue".to_owned(),
            400_000
        )]
    );
    let mut expected_catchup = Vec::new();
    for (offset, status) in [
        (-21, "overdue"),
        (-14, "overdue"),
        (-7, "overdue"),
        (0, "pending"),
        (7, "pending"),
    ] {
        expected_catchup.push((
            d(offset).await,
            status.to_owned(),
            "Catchup".to_owned(),
            500_000,
        ));
    }
    assert_eq!(reminder_rows(&pool, &catchup_tpl).await, expected_catchup);

    // Filter status dan boundary overdue hanya ketika today > due_date.
    let overdue = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders?status=overdue"),
    );
    assert_eq!(overdue.status, 200, "body={}", overdue.body);
    let overdue_json = overdue.json();
    assert_eq!(overdue_json["meta"]["total"], 4);
    for row in overdue_json["data"].as_array().expect("array") {
        assert_eq!(row["status"], "overdue");
        assert!(row["dueDate"].as_str().expect("due") < today.as_str());
    }

    let pending = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders?status=pending"),
    );
    assert_eq!(pending.status, 200, "body={}", pending.body);
    assert_eq!(pending.json()["meta"]["total"], 4);

    let confirmed = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders?status=confirmed"),
    );
    assert_eq!(confirmed.status, 200, "body={}", confirmed.body);
    assert_eq!(confirmed.json()["meta"]["total"], 0);

    let bad_filter = auth_get(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders?status=selesai"),
    );
    assert_eq!(bad_filter.status, 400, "body={}", bad_filter.body);

    // List berulang tidak membuat duplikat.
    let repeated = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(repeated.status, 200, "body={}", repeated.body);
    assert_eq!(repeated.json()["meta"]["total"], 8);

    // Perubahan template hanya memengaruhi reminder yang belum terbentuk.
    let patched_h7 = patch_template(
        server.addr,
        &owner,
        &store_id,
        &h7_tpl,
        &json!({ "name": "H7 Diubah", "estimatedAmount": 250_000 }),
    )
    .await;
    assert_eq!(patched_h7.status, 200, "body={}", patched_h7.body);
    assert_eq!(
        reminder_rows(&pool, &h7_tpl).await,
        vec![(
            plus_7.clone(),
            "pending".to_owned(),
            "H7".to_owned(),
            200_000
        )],
        "snapshot reminder lama harus tetap"
    );
    let patched_future = patch_template(
        server.addr,
        &owner,
        &store_id,
        &future_tpl,
        &json!({
            "name": "Future Baru",
            "estimatedAmount": 222_222,
            "cycleStartDate": plus_7,
            "frequency": "monthly",
        }),
    )
    .await;
    assert_eq!(patched_future.status, 200, "body={}", patched_future.body);
    let listed_after_patch = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(listed_after_patch.status, 200);
    assert_eq!(listed_after_patch.json()["meta"]["total"], 9);
    assert_eq!(
        reminder_rows(&pool, &future_tpl).await,
        vec![(
            plus_7.clone(),
            "pending".to_owned(),
            "Future Baru".to_owned(),
            222_222
        )]
    );

    // Deaktivasi menghentikan generation tanpa mengubah reminder historis.
    let deactivate_catchup = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{catchup_tpl}/deactivate"),
        &json!({}),
    );
    assert_eq!(
        deactivate_catchup.status, 200,
        "body={}",
        deactivate_catchup.body
    );
    let inactive_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Inactive",
        600_000,
        &fixed,
        &d(-14).await,
        "weekly",
    )
    .await;
    let deactivate_inactive = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{inactive_tpl}/deactivate"),
        &json!({}),
    );
    assert_eq!(
        deactivate_inactive.status, 200,
        "body={}",
        deactivate_inactive.body
    );
    let while_inactive = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(while_inactive.status, 200);
    assert_eq!(while_inactive.json()["meta"]["total"], 9);
    assert!(reminder_rows(&pool, &inactive_tpl).await.is_empty());
    assert_eq!(reminder_rows(&pool, &catchup_tpl).await.len(), 5);

    // Reaktivasi memakai Continue Recurrence dengan anchor semula.
    let reactivate_inactive = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{inactive_tpl}/activate"),
        &json!({}),
    );
    assert_eq!(
        reactivate_inactive.status, 200,
        "body={}",
        reactivate_inactive.body
    );
    let reactivate_catchup = auth_post(
        server.addr,
        &owner,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates/{catchup_tpl}/activate"),
        &json!({}),
    );
    assert_eq!(
        reactivate_catchup.status, 200,
        "body={}",
        reactivate_catchup.body
    );
    let after_reactivate = list_reminders(server.addr, &staff, &store_id).await;
    assert_eq!(
        after_reactivate.status, 200,
        "body={}",
        after_reactivate.body
    );
    assert_eq!(after_reactivate.json()["meta"]["total"], 13);
    let inactive_rows = reminder_rows(&pool, &inactive_tpl).await;
    assert_eq!(
        inactive_rows
            .iter()
            .map(|(due, status, _, _)| (due.as_str(), status.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (d(-14).await.as_str(), "overdue"),
            (d(-7).await.as_str(), "overdue"),
            (today.as_str(), "pending"),
            (plus_7.as_str(), "pending"),
        ]
    );
    assert_eq!(reminder_rows(&pool, &catchup_tpl).await.len(), 5);

    // Generation bersamaan oleh owner dan staff (membership row berbeda)
    // tidak boleh menghasilkan reminder ganda.
    let concurrent_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Concurrent",
        700_000,
        &fixed,
        &d(-28).await,
        "weekly",
    )
    .await;
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for index in 0..8 {
        let token = if index % 2 == 0 {
            owner.clone()
        } else {
            staff.clone()
        };
        handles.push(spawn_list_reminder_request(
            server.addr,
            token,
            store_id.clone(),
            Arc::clone(&barrier),
        ));
    }
    for handle in handles {
        let (status, body) = handle.join().expect("thread list reminder");
        assert_eq!(status, 200, "concurrent list body={body}");
    }
    let concurrent_rows = reminder_rows(&pool, &concurrent_tpl).await;
    assert_eq!(concurrent_rows.len(), 6);
    let (total, distinct): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT due_date) \
         FROM fixed_expense_reminders WHERE template_id = $1::uuid",
    )
    .bind(&concurrent_tpl)
    .fetch_one(pool.pool())
    .await
    .expect("hitung duplikasi reminder");
    assert_eq!((total, distinct), (6, 6));
    let unique_due_dates: Vec<String> = concurrent_rows
        .iter()
        .map(|(due, _, _, _)| due.clone())
        .collect();
    assert_eq!(
        unique_due_dates,
        vec![
            d(-28).await,
            d(-21).await,
            d(-14).await,
            d(-7).await,
            today.clone(),
            plus_7.clone(),
        ]
    );

    let final_list = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(final_list.status, 200);
    assert_eq!(final_list.json()["meta"]["total"], 19);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reminder_timezone_comes_from_authenticated_user_profile() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let category = category_id(&pool).await;

    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let staff_tz = "Pacific/Pago_Pago";
    let owner_tz = "Pacific/Kiritimati";

    // Registrasi dengan timezone valid disimpan dan dikembalikan di profil.
    let registered_owner = register_with_timezone(server.addr, "Owner", &owner_email, owner_tz);
    assert_eq!(
        registered_owner.status, 201,
        "body={}",
        registered_owner.body
    );
    assert_eq!(registered_owner.json()["user"]["timezone"], owner_tz);
    let registered_staff = register_with_timezone(server.addr, "Staff", &staff_email, staff_tz);
    assert_eq!(
        registered_staff.status, 201,
        "body={}",
        registered_staff.body
    );
    assert_eq!(registered_staff.json()["user"]["timezone"], staff_tz);

    // Timezone tidak valid ditolak, bukan jatuh ke default/server.
    let invalid_tz_email = format!("{prefix}-invalid@example.com");
    let invalid_tz = register_with_timezone(
        server.addr,
        "Invalid",
        &invalid_tz_email,
        "Mars/Olympus_Mons",
    );
    assert_eq!(invalid_tz.status, 400, "body={}", invalid_tz.body);
    assert_eq!(invalid_tz.json()["error"]["code"], "VALIDATION_ERROR");
    assert_eq!(
        invalid_tz.json()["error"]["fields"]["timezone"],
        "Zona waktu harus berupa nama IANA yang valid, misalnya Asia/Jakarta."
    );

    let owner = login(server.addr, &owner_email);
    let staff = login(server.addr, &staff_email);
    let me = auth_get(server.addr, &owner, "/api/v1/auth/me");
    assert_eq!(me.status, 200, "body={}", me.body);
    assert_eq!(me.json()["user"]["timezone"], owner_tz);

    let store_id =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko"), category).await;
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;
    let fixed = seed_category(&pool, &store_id, "Sewa", "expense", Some("fixed"), true).await;

    let today_owner = local_today(&pool, owner_tz).await;
    let today_staff = local_today(&pool, staff_tz).await;
    assert!(
        today_owner > today_staff,
        "UTC+14 harus selalu lebih maju dari UTC-11: owner={today_owner} staff={today_staff}"
    );
    let boundary_anchor = shift_date(&pool, &today_owner, 7).await;

    // Template T1 berjarak H-7 tepat bagi owner, tetapi > H-7 bagi staff.
    let boundary_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Boundary",
        100_000,
        &fixed,
        &boundary_anchor,
        "monthly",
    )
    .await;

    // Staff melihat lebih dulu: belum eligible pada zona waktunya.
    let staff_first = list_reminders(server.addr, &staff, &store_id).await;
    assert_eq!(staff_first.status, 200, "body={}", staff_first.body);
    let staff_first_json = staff_first.json();
    assert_eq!(staff_first_json["meta"]["today"], today_staff);
    assert_eq!(staff_first_json["meta"]["timezone"], staff_tz);
    assert_eq!(staff_first_json["meta"]["total"], 0);
    assert!(reminder_rows(&pool, &boundary_tpl).await.is_empty());

    // Owner melihat pada tanggal lokalnya: tepat H-7 sehingga reminder dibuat.
    let owner_second = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(owner_second.status, 200, "body={}", owner_second.body);
    let owner_second_json = owner_second.json();
    assert_eq!(owner_second_json["meta"]["today"], today_owner);
    assert_eq!(owner_second_json["meta"]["timezone"], owner_tz);
    assert_eq!(owner_second_json["meta"]["total"], 1);
    assert_eq!(
        reminder_rows(&pool, &boundary_tpl).await,
        vec![(
            boundary_anchor.clone(),
            "pending".to_owned(),
            "Boundary".to_owned(),
            100_000
        )]
    );

    // Status pending/overdue mengikuti tanggal lokal pengguna yang membaca.
    let status_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Status",
        200_000,
        &fixed,
        &today_staff,
        "monthly",
    )
    .await;

    let staff_read = list_reminders(server.addr, &staff, &store_id).await;
    assert_eq!(staff_read.status, 200, "body={}", staff_read.body);
    let staff_rows = reminder_rows(&pool, &status_tpl).await;
    assert_eq!(staff_rows.len(), 1);
    assert_eq!(staff_rows[0].0, today_staff);
    assert_eq!(staff_rows[0].1, "pending");

    let owner_read = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(owner_read.status, 200, "body={}", owner_read.body);
    let owner_rows = reminder_rows(&pool, &status_tpl).await;
    assert_eq!(owner_rows.len(), 1);
    assert_eq!(owner_rows[0].1, "overdue");

    let staff_read_again = list_reminders(server.addr, &staff, &store_id).await;
    assert_eq!(
        staff_read_again.status, 200,
        "body={}",
        staff_read_again.body
    );
    assert_eq!(reminder_rows(&pool, &status_tpl).await[0].1, "pending");

    // Profil timezone dapat diperbarui admin lewat PATCH /users/{id}.
    let owner_id = user_id(&pool, &owner_email).await;
    sqlx::query("UPDATE users SET platform_role = 'admin' WHERE id = $1::uuid")
        .bind(&owner_id)
        .execute(pool.pool())
        .await
        .expect("promosi owner menjadi admin uji");
    let admin_token = login(server.addr, &owner_email);
    let updated = auth_patch(
        server.addr,
        &admin_token,
        &format!("/api/v1/users/{owner_id}"),
        &json!({ "timezone": "Asia/Makassar" }),
    );
    assert_eq!(updated.status, 200, "body={}", updated.body);
    assert_eq!(updated.json()["user"]["timezone"], "Asia/Makassar");
    let updated_invalid = auth_patch(
        server.addr,
        &admin_token,
        &format!("/api/v1/users/{owner_id}"),
        &json!({ "timezone": "Not/A_Zone" }),
    );
    assert_eq!(updated_invalid.status, 400, "body={}", updated_invalid.body);
    assert_eq!(updated_invalid.json()["error"]["code"], "VALIDATION_ERROR");

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn payment_confirmation_is_atomic_and_uses_financial_foundation() {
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

    let store_a =
        create_store_via_api(server.addr, &owner, &format!("{prefix} Toko A"), category).await;
    let store_b =
        create_store_via_api(server.addr, &owner_b, &format!("{prefix} Toko B"), category).await;
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_a, "staff").await;

    let fixed = seed_category(&pool, &store_a, "Sewa", "expense", Some("fixed"), true).await;
    let bank_account = seed_account(&pool, &store_a, "Bank", "bank", true).await;
    let inactive_account = seed_account(&pool, &store_a, "Tutup", "cash", false).await;
    let account_b = seed_account(&pool, &store_b, "Bank B", "bank", true).await;

    let today = local_today(&pool, JAKARTA).await;
    let _template_id = create_template_ok(
        server.addr,
        &owner,
        &store_a,
        "Sewa Toko",
        1_500_000,
        &fixed,
        &today,
        "monthly",
    )
    .await;
    let listed = list_reminders(server.addr, &owner, &store_a).await;
    assert_eq!(listed.status, 200, "body={}", listed.body);
    let reminder = listed.json()["data"][0].clone();
    let reminder_id = reminder["id"].as_str().expect("reminder id").to_owned();
    assert_eq!(reminder["status"], "pending");
    assert_eq!(reminder["dueDate"], today);
    assert_eq!(reminder["snapshotName"], "Sewa Toko");
    assert_eq!(reminder["snapshotEstimatedAmount"], 1_500_000);
    assert_eq!(reminder["snapshotExpenseCategoryId"], fixed);

    // Validasi input pembayaran; seluruhnya gagal tanpa efek finansial.
    let invalid_cases = [
        (
            "nominal nol",
            confirm_payload(0, "2026-03-31", "Bayar", &bank_account),
        ),
        (
            "nominal negatif",
            confirm_payload(-10, "2026-03-31", "Bayar", &bank_account),
        ),
        (
            "tanggal salah",
            confirm_payload(1_500_000, "2026-02-30", "Bayar", &bank_account),
        ),
        (
            "deskripsi kosong",
            confirm_payload(1_500_000, "2026-03-31", "   ", &bank_account),
        ),
        (
            "akun toko lain",
            confirm_payload(1_500_000, "2026-03-31", "Bayar", &account_b),
        ),
        (
            "akun tidak aktif",
            confirm_payload(1_500_000, "2026-03-31", "Bayar", &inactive_account),
        ),
        (
            "akun tidak ada",
            confirm_payload(
                1_500_000,
                "2026-03-31",
                "Bayar",
                "00000000-0000-4000-8000-000000000999",
            ),
        ),
    ];
    for (label, payload) in &invalid_cases {
        let reply = confirm_reminder(server.addr, &staff, &store_a, &reminder_id, payload).await;
        assert_eq!(reply.status, 400, "{label}: body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "VALIDATION_ERROR");
    }
    let missing_account = confirm_reminder(
        server.addr,
        &staff,
        &store_a,
        &reminder_id,
        &json!({
            "actualAmount": 1_500_000,
            "transactionDate": "2026-03-31",
            "description": "Bayar",
        }),
    )
    .await;
    assert_eq!(missing_account.status, 400, "body={}", missing_account.body);

    let manipulated_body = confirm_reminder(
        server.addr,
        &staff,
        &store_a,
        &reminder_id,
        &json!({
            "actualAmount": 1_500_000,
            "transactionDate": "2026-03-31",
            "description": "Bayar",
            "accountId": bank_account,
            "timezone": "UTC",
        }),
    )
    .await;
    assert_eq!(
        manipulated_body.status, 400,
        "body={}",
        manipulated_body.body
    );
    assert_eq!(count_transactions(&pool, &store_a).await, 0);
    assert_eq!(count_cash_movements(&pool, &store_a).await, 0);

    // Kategori harus tetap valid/aktif pada saat konfirmasi.
    sqlx::query("UPDATE financial_categories SET is_active = false WHERE id = $1::uuid")
        .bind(&fixed)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan kategori uji");
    let inactive_category = confirm_reminder(
        server.addr,
        &staff,
        &store_a,
        &reminder_id,
        &confirm_payload(1_500_000, "2026-03-31", "Bayar", &bank_account),
    )
    .await;
    assert_eq!(
        inactive_category.status, 409,
        "body={}",
        inactive_category.body
    );
    assert_eq!(inactive_category.json()["error"]["code"], "CONFLICT");
    assert_eq!(count_transactions(&pool, &store_a).await, 0);
    sqlx::query("UPDATE financial_categories SET is_active = true WHERE id = $1::uuid")
        .bind(&fixed)
        .execute(pool.pool())
        .await
        .expect("aktifkan kembali kategori uji");

    // Staff mengonfirmasi dengan nominal aktual berbeda dan akun eksplisit.
    let transaction_date = "2026-03-31";
    let confirmed = confirm_reminder(
        server.addr,
        &staff,
        &store_a,
        &reminder_id,
        &confirm_payload(
            1_750_000,
            transaction_date,
            "  Bayar sewa Maret  ",
            &bank_account,
        ),
    )
    .await;
    assert_eq!(confirmed.status, 200, "body={}", confirmed.body);
    let confirmed_json = confirmed.json();
    assert_eq!(confirmed_json["status"], "confirmed");
    let transaction_id = confirmed_json["actualTransactionId"]
        .as_str()
        .expect("actual transaction id")
        .to_owned();
    assert!(confirmed_json["confirmedAt"].is_string());
    assert_eq!(confirmed_json["snapshotName"], "Sewa Toko");
    assert_eq!(confirmed_json["snapshotEstimatedAmount"], 1_500_000);
    assert_eq!(confirmed_json["snapshotExpenseCategoryId"], fixed);

    let tx_row: (
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT id::text, transaction_type, source_type, expense_type, amount, \
                    category_id::text, description, due_date::text, created_by::text, \
                    to_char(occurred_at AT TIME ZONE $2::text, 'YYYY-MM-DD HH24:MI:SS') \
             FROM financial_transactions WHERE store_id = $1::uuid",
    )
    .bind(&store_a)
    .bind(JAKARTA)
    .fetch_one(pool.pool())
    .await
    .expect("transaksi finansial hasil konfirmasi");
    assert_eq!(tx_row.0, transaction_id);
    assert_eq!(tx_row.1, "expense");
    assert_eq!(tx_row.2, "manual");
    assert_eq!(tx_row.3, "fixed");
    assert_eq!(tx_row.4, 1_750_000);
    assert_eq!(tx_row.5, fixed);
    assert_eq!(tx_row.6, "Bayar sewa Maret");
    assert_eq!(tx_row.7, today);
    assert_eq!(tx_row.8, staff_id);
    assert_eq!(tx_row.9, "2026-03-31 00:00:00");

    let movement_row: (String, String, i64, String, String) = sqlx::query_as(
        "SELECT transaction_id::text, direction, amount, account_id::text, created_by::text \
         FROM financial_cash_movements WHERE store_id = $1::uuid",
    )
    .bind(&store_a)
    .fetch_one(pool.pool())
    .await
    .expect("cash movement hasil konfirmasi");
    assert_eq!(movement_row.0, transaction_id);
    assert_eq!(movement_row.1, "outflow");
    assert_eq!(movement_row.2, 1_750_000);
    assert_eq!(movement_row.3, bank_account);
    assert_eq!(movement_row.4, staff_id);
    assert_eq!(count_transactions(&pool, &store_a).await, 1);
    assert_eq!(count_cash_movements(&pool, &store_a).await, 1);

    // Konfirmasi duplikat ditolak tanpa transaksi/movement ganda.
    let duplicate = confirm_reminder(
        server.addr,
        &owner,
        &store_a,
        &reminder_id,
        &confirm_payload(1_750_000, transaction_date, "Bayar lagi", &bank_account),
    )
    .await;
    assert_eq!(duplicate.status, 409, "body={}", duplicate.body);
    assert_eq!(duplicate.json()["error"]["code"], "CONFLICT");
    assert_eq!(count_transactions(&pool, &store_a).await, 1);
    assert_eq!(count_cash_movements(&pool, &store_a).await, 1);
    let stored_tx_id: String = sqlx::query_scalar(
        "SELECT actual_transaction_id::text FROM fixed_expense_reminders WHERE id = $1::uuid",
    )
    .bind(&reminder_id)
    .fetch_one(pool.pool())
    .await
    .expect("actual transaction reminder tersimpan");
    assert_eq!(stored_tx_id, transaction_id);

    // Kegagalan insert cash movement harus me-rollback expense transaction
    // dan tidak mengubah status reminder.
    let overdue_tpl = create_template_ok(
        server.addr,
        &owner,
        &store_a,
        "Listrik",
        500_000,
        &fixed,
        &shift_date(&pool, &today, -1).await,
        "monthly",
    )
    .await;
    let listed_second = list_reminders(server.addr, &owner, &store_a).await;
    assert_eq!(listed_second.status, 200);
    let reminders_json = listed_second.json();
    let overdue_reminder = reminders_json["data"]
        .as_array()
        .expect("array")
        .iter()
        .find(|row| row["templateId"] == overdue_tpl)
        .expect("reminder overdue")
        .clone();
    let overdue_id = overdue_reminder["id"]
        .as_str()
        .expect("reminder overdue id")
        .to_owned();
    assert_eq!(overdue_reminder["status"], "overdue");

    let create_trigger = format!(
        "CREATE OR REPLACE FUNCTION fin03a_fail_cash_movement() RETURNS trigger \
         LANGUAGE plpgsql AS $$ \
         BEGIN \
             IF NEW.store_id = '{}'::uuid AND NEW.amount = 987654 THEN \
                 RAISE EXCEPTION 'forced cash movement failure'; \
             END IF; \
             RETURN NEW; \
         END; \
         $$",
        store_a.replace('\'', "''")
    );
    sqlx::query(&create_trigger)
        .execute(pool.pool())
        .await
        .expect("buat fungsi trigger gagal cash movement");
    sqlx::query(
        "CREATE TRIGGER fin03a_fail_cash_movement_trg \
         BEFORE INSERT ON financial_cash_movements \
         FOR EACH ROW EXECUTE FUNCTION fin03a_fail_cash_movement()",
    )
    .execute(pool.pool())
    .await
    .expect("pasang trigger gagal cash movement");

    let failed = confirm_reminder(
        server.addr,
        &owner,
        &store_a,
        &overdue_id,
        &confirm_payload(987_654, &today, "Gagal", &bank_account),
    )
    .await;

    let _ = sqlx::query(
        "DROP TRIGGER IF EXISTS fin03a_fail_cash_movement_trg ON financial_cash_movements",
    )
    .execute(pool.pool())
    .await;
    let _ = sqlx::query("DROP FUNCTION IF EXISTS fin03a_fail_cash_movement()")
        .execute(pool.pool())
        .await;

    assert_eq!(failed.status, 500, "body={}", failed.body);
    assert_eq!(failed.json()["error"]["code"], "INTERNAL_ERROR");
    assert_eq!(count_transactions(&pool, &store_a).await, 1);
    assert_eq!(count_cash_movements(&pool, &store_a).await, 1);
    let rolled_back: (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT status, actual_transaction_id::text, confirmed_at::text \
         FROM fixed_expense_reminders WHERE id = $1::uuid",
    )
    .bind(&overdue_id)
    .fetch_one(pool.pool())
    .await
    .expect("status reminder setelah rollback");
    assert_eq!(rolled_back, ("overdue".to_owned(), None, None));

    // Setelah kegagalan dihapus, konfirmasi reminder yang sama berhasil.
    let recovered = confirm_reminder(
        server.addr,
        &owner,
        &store_a,
        &overdue_id,
        &confirm_payload(500_000, &today, "Listrik recovered", &bank_account),
    )
    .await;
    assert_eq!(recovered.status, 200, "body={}", recovered.body);
    assert_eq!(recovered.json()["status"], "confirmed");
    assert_eq!(count_transactions(&pool, &store_a).await, 2);
    assert_eq!(count_cash_movements(&pool, &store_a).await, 2);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_duplicate_confirmation_creates_only_one_transaction() {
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
    let staff_id = user_id(&pool, &staff_email).await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;
    let fixed = seed_category(&pool, &store_id, "Sewa", "expense", Some("fixed"), true).await;
    let account = seed_account(&pool, &store_id, "Bank", "bank", true).await;
    let today = local_today(&pool, JAKARTA).await;

    let template_id = create_template_ok(
        server.addr,
        &owner,
        &store_id,
        "Sewa",
        900_000,
        &fixed,
        &today,
        "monthly",
    )
    .await;
    let listed = list_reminders(server.addr, &owner, &store_id).await;
    assert_eq!(listed.status, 200, "body={}", listed.body);
    let reminder_json = listed.json();
    let reminder = reminder_json["data"]
        .as_array()
        .expect("array")
        .iter()
        .find(|row| row["templateId"] == template_id)
        .expect("reminder dibuat")
        .clone();
    let reminder_id = reminder["id"].as_str().expect("reminder id").to_owned();

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for (token, amount, description) in [
        (owner.clone(), 111_111_i64, "Konfirmasi owner"),
        (staff.clone(), 222_222_i64, "Konfirmasi staff"),
    ] {
        let addr = server.addr;
        let store_id = store_id.clone();
        let reminder_id = reminder_id.clone();
        let account = account.clone();
        let transaction_date = today.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let payload = confirm_payload(amount, &transaction_date, description, &account);
            barrier.wait();
            let reply = auth_post(
                addr,
                &token,
                &format!("/api/v1/stores/{store_id}/fixed-expense-reminders/{reminder_id}/confirm"),
                &payload,
            );
            (reply.status, reply.body)
        }));
    }
    let mut statuses = Vec::new();
    for handle in handles {
        let (status, body) = handle.join().expect("thread konfirmasi");
        if status == 409 {
            let parsed: Value = serde_json::from_str(&body).expect("body konflik JSON");
            assert_eq!(parsed["error"]["code"], "CONFLICT");
        }
        statuses.push(status);
    }
    statuses.sort_unstable();
    assert_eq!(statuses, vec![200, 409]);

    assert_eq!(count_transactions(&pool, &store_id).await, 1);
    assert_eq!(count_cash_movements(&pool, &store_id).await, 1);
    let (status, tx_id, amount): (String, String, i64) = sqlx::query_as(
        "SELECT r.status, r.actual_transaction_id::text, ft.amount \
         FROM fixed_expense_reminders r \
         JOIN financial_transactions ft ON ft.id = r.actual_transaction_id \
         WHERE r.id = $1::uuid",
    )
    .bind(&reminder_id)
    .fetch_one(pool.pool())
    .await
    .expect("reminder terkonfirmasi tunggal");
    assert_eq!(status, "confirmed");
    assert!(amount == 111_111 || amount == 222_222);
    let movement_tx_id: String = sqlx::query_scalar(
        "SELECT transaction_id::text FROM financial_cash_movements WHERE store_id = $1::uuid",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("cash movement tunggal");
    assert_eq!(movement_tx_id, tx_id);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}
