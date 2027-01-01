//! Integration test FIN-08 melalui router Axum aktif dan PostgreSQL nyata:
//! backfill kategori sistem `Other` fixed per toko, provisioning atomik toko
//! baru, unique partial index anti-duplikasi, integrasi FIN-07/FIN-03A tanpa
//! membuat expense terlalu dini, konfirmasi reminder, dan isolasi tenant.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi sampai `0014` atau lebih baru.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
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
const JAKARTA: &str = "Asia/Jakarta";
const MIGRATION_0014_SQL: &str =
    include_str!("../migrations/0014_default_fixed_expense_category_other.sql");

static PREFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = PREFIX_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("fin08-{tag}-{}-{nanos}-{counter}", std::process::id())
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
    let (database_url, cert_path) =
        common::optional_test_database_tls("fin08_default_fixed_expense_category")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "fin08_default_fixed_expense_category",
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
         WHERE version = '0014_default_fixed_expense_category_other.sql'",
    )
    .fetch_optional(pool.pool())
    .await
    .expect("cek ledger migrasi 0014");
    assert!(
        migration_applied.is_some(),
        "migrasi 0014 belum diterapkan; jalankan `cargo run --bin migrate` pada database test"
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

async fn register_and_login(addr: SocketAddr, email: &str) -> String {
    let reply = register(addr, "Pengguna Uji", email);
    assert_eq!(reply.status, 201, "register {email}: body={}", reply.body);
    login(addr, email)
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

async fn count_system_other(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_categories \
         WHERE store_id = $1::uuid AND name = 'Other' \
           AND transaction_type = 'expense' AND expense_type = 'fixed' \
           AND is_system = true",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung kategori sistem Other")
}

async fn count_transactions(pool: &SqlxPool, store_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_transactions WHERE store_id = $1::uuid",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung transaksi finansial")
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

async fn local_today(pool: &SqlxPool) -> String {
    sqlx::query_scalar("SELECT ((now() AT TIME ZONE $1::text)::date)::text")
        .bind(JAKARTA)
        .fetch_one(pool.pool())
        .await
        .expect("tanggal lokal Jakarta")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_backfill_is_idempotent_and_preserves_user_categories() {
    let Some((_server, pool, prefix)) = setup().await else {
        return;
    };
    let category_id = category_id(&pool).await;
    let suffix = format!("{prefix}-{}-{}", std::process::id(), fastrand_nanos());

    let insert_store = |name: String| {
        let pool = Arc::clone(&pool);
        async move {
            sqlx::query_scalar::<_, String>(
                "INSERT INTO stores (name, category_id) VALUES ($1, $2) RETURNING id::text",
            )
            .bind(name)
            .bind(category_id)
            .fetch_one(pool.pool())
            .await
            .expect("insert store langsung")
        }
    };

    // Toko lama tanpa kategori target.
    let store_without_target = insert_store(format!("Toko FIN08 Kosong {suffix}")).await;
    // Toko dengan kategori user non-system bernama Other (tidak boleh diubah).
    let store_user_other = insert_store(format!("Toko FIN08 User Other {suffix}")).await;
    let user_other_id: String = sqlx::query_scalar(
        "INSERT INTO financial_categories \
            (store_id, name, transaction_type, expense_type, is_system, is_active, is_default) \
         VALUES ($1::uuid, 'Other', 'expense', 'fixed', false, true, false) \
         RETURNING id::text",
    )
    .bind(&store_user_other)
    .fetch_one(pool.pool())
    .await
    .expect("insert kategori user Other");
    // Toko yang sudah memiliki target seed sistem (tidak boleh diduplikasi).
    let store_existing_target = insert_store(format!("Toko FIN08 Target Ada {suffix}")).await;
    let existing_target_id: String = sqlx::query_scalar(
        "INSERT INTO financial_categories \
            (store_id, name, transaction_type, expense_type, is_system, is_active, is_default) \
         VALUES ($1::uuid, 'Other', 'expense', 'fixed', true, true, false) \
         RETURNING id::text",
    )
    .bind(&store_existing_target)
    .fetch_one(pool.pool())
    .await
    .expect("insert target seed existing");

    // Jalankan migration sesuai mekanisme project (SQL migrasi + ledger efektif
    // sudah tercatat); SQL harus idempotent untuk backfill.
    sqlx::raw_sql(MIGRATION_0014_SQL)
        .execute(pool.pool())
        .await
        .expect("menjalankan ulang SQL migrasi 0014 harus aman");

    // 1) Toko tanpa target mendapat tepat satu sistem Other fixed sesuai locked rule.
    assert_eq!(count_system_other(&pool, &store_without_target).await, 1);
    let row: (String, String, Option<String>, bool, bool, bool) = sqlx::query_as(
        "SELECT name, transaction_type, expense_type, is_system, is_active, is_default \
         FROM financial_categories \
         WHERE store_id = $1::uuid AND is_system = true AND name = 'Other'",
    )
    .bind(&store_without_target)
    .fetch_one(pool.pool())
    .await
    .expect("row Other hasil backfill");
    assert_eq!(row.0, "Other");
    assert_eq!(row.1, "expense");
    assert_eq!(row.2.as_deref(), Some("fixed"));
    assert!(row.3);
    assert!(row.4);
    assert!(!row.5);

    // 2) Kategori user non-system Other tetap utuh; seed sistem ditambahkan terpisah.
    assert_eq!(count_system_other(&pool, &store_user_other).await, 1);
    let user_row: (String, String, Option<String>, bool, bool, bool) = sqlx::query_as(
        "SELECT name, transaction_type, expense_type, is_system, is_active, is_default \
         FROM financial_categories WHERE id = $1::uuid",
    )
    .bind(&user_other_id)
    .fetch_one(pool.pool())
    .await
    .expect("row user Other tetap ada");
    assert_eq!(user_row.0, "Other");
    assert_eq!(user_row.1, "expense");
    assert_eq!(user_row.2.as_deref(), Some("fixed"));
    assert!(!user_row.3);
    assert!(user_row.4);
    assert!(!user_row.5);
    let total_named_other: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_categories \
         WHERE store_id = $1::uuid AND name = 'Other'",
    )
    .bind(&store_user_other)
    .fetch_one(pool.pool())
    .await
    .expect("hitung kategori Other toko user");
    assert_eq!(total_named_other, 2);

    // 3) Toko yang sudah punya target tidak mendapat duplikat; ID target tetap.
    assert_eq!(count_system_other(&pool, &store_existing_target).await, 1);
    let target_id: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_categories \
         WHERE store_id = $1::uuid AND is_system = true AND name = 'Other'",
    )
    .bind(&store_existing_target)
    .fetch_one(pool.pool())
    .await
    .expect("target existing tetap satu");
    assert_eq!(target_id, existing_target_id);

    // Jalankan sekali lagi: tetap tidak ada duplikat.
    sqlx::raw_sql(MIGRATION_0014_SQL)
        .execute(pool.pool())
        .await
        .expect("menjalankan ulang SQL migrasi 0014 kedua kali harus aman");
    for store_id in [
        &store_without_target,
        &store_user_other,
        &store_existing_target,
    ] {
        assert_eq!(count_system_other(&pool, store_id).await, 1);
    }

    cleanup_store(&pool, &store_without_target).await;
    cleanup_store(&pool, &store_user_other).await;
    cleanup_store(&pool, &store_existing_target).await;
}

fn fastrand_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_store_provisions_other_atomically_and_enforces_uniqueness() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let token = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_store_id, "Toko FIN08 Baru").await;

    // 1) Penjualan, Other, dan Kas dibuat dalam transaksi pembuatan toko.
    let categories: Vec<(String, String, Option<String>, bool, bool, bool)> = sqlx::query_as(
        "SELECT name, transaction_type, expense_type, is_system, is_active, is_default \
         FROM financial_categories WHERE store_id = $1::uuid ORDER BY name",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("kategori hasil provisioning toko");
    assert_eq!(
        categories,
        vec![
            (
                "Other".to_owned(),
                "expense".to_owned(),
                Some("fixed".to_owned()),
                true,
                true,
                false,
            ),
            (
                "Penjualan".to_owned(),
                "income".to_owned(),
                None,
                true,
                true,
                true,
            ),
        ]
    );
    let accounts: Vec<(String, String, bool, bool)> = sqlx::query_as(
        "SELECT name, account_type, is_default, is_active \
         FROM financial_accounts WHERE store_id = $1::uuid",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("akun hasil provisioning toko");
    assert_eq!(
        accounts,
        vec![("Kas".to_owned(), "cash".to_owned(), true, true)]
    );
    assert_eq!(count_system_other(&pool, &store_id).await, 1);

    // 2) Unique partial index menolak duplikat sistem Other fixed pada toko sama.
    let duplicate = sqlx::query(
        "INSERT INTO financial_categories \
            (store_id, name, transaction_type, expense_type, is_system, is_active, is_default) \
         VALUES ($1::uuid, 'Other', 'expense', 'fixed', true, true, false)",
    )
    .bind(&store_id)
    .execute(pool.pool())
    .await;
    let err = duplicate.expect_err("duplikat sistem Other harus ditolak unique index");
    let db_err = err
        .as_database_error()
        .expect("error database unique violation");
    assert_eq!(db_err.code().as_deref(), Some("23505"));
    assert_eq!(count_system_other(&pool, &store_id).await, 1);

    // Kategori user non-system bernama Other tetap boleh dibuat (lewat FIN-07).
    let user_other = auth_post(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/financial-categories"),
        &json!({ "name": "Other", "transactionType": "expense", "expenseType": "fixed" }),
    );
    assert_eq!(user_other.status, 201, "body={}", user_other.body);
    assert_eq!(user_other.json()["category"]["isSystem"], false);
    // Kategori non-target lain juga tidak dibatasi.
    let other_system_named = sqlx::query_scalar::<_, String>(
        "INSERT INTO financial_categories \
            (store_id, name, transaction_type, expense_type, is_system, is_active, is_default) \
         VALUES ($1::uuid, 'Sewa Sistem', 'expense', 'fixed', true, true, false) \
         RETURNING id::text",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("kategori sistem fixed bernama lain boleh dibuat");
    assert!(!other_system_named.is_empty());
    assert_eq!(count_system_other(&pool, &store_id).await, 1);

    // 3) Kegagalan insert Other me-rollback toko, membership, dan default lain.
    let fail_name = format!("{prefix} Gagal Other");
    let escaped = fail_name.replace('\'', "''");
    let create_function = format!(
        "CREATE OR REPLACE FUNCTION fin08_fail_other_default() RETURNS trigger \
         LANGUAGE plpgsql AS $$ \
         BEGIN \
             IF NEW.name = 'Other' AND NEW.is_system = true AND EXISTS ( \
                 SELECT 1 FROM stores WHERE id = NEW.store_id AND name = '{escaped}' \
             ) THEN \
                 RAISE EXCEPTION 'forced Other provisioning failure'; \
             END IF; \
             RETURN NEW; \
         END; \
         $$"
    );
    sqlx::query(&create_function)
        .execute(pool.pool())
        .await
        .expect("buat fungsi trigger uji provisioning Other");
    sqlx::query(
        "CREATE TRIGGER fin08_fail_other_default_trg \
         BEFORE INSERT ON financial_categories \
         FOR EACH ROW EXECUTE FUNCTION fin08_fail_other_default()",
    )
    .execute(pool.pool())
    .await
    .expect("pasang trigger uji provisioning Other");

    let failed = auth_post(
        addr,
        &token,
        "/api/v1/stores",
        &json!({ "name": fail_name, "categoryId": category_store_id }),
    );

    let _ =
        sqlx::query("DROP TRIGGER IF EXISTS fin08_fail_other_default_trg ON financial_categories")
            .execute(pool.pool())
            .await;
    let _ = sqlx::query("DROP FUNCTION IF EXISTS fin08_fail_other_default()")
        .execute(pool.pool())
        .await;

    assert_eq!(failed.status, 500, "body={}", failed.body);
    assert_eq!(failed.error_code(), "INTERNAL_ERROR");
    let failed_stores: i64 =
        sqlx::query_scalar("SELECT count(*)::bigint FROM stores WHERE name = $1")
            .bind(&fail_name)
            .fetch_one(pool.pool())
            .await
            .expect("hitung toko gagal");
    assert_eq!(failed_stores, 0, "toko gagal harus di-rollback");
    let orphan_categories: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM financial_categories fc \
         JOIN stores s ON s.id = fc.store_id WHERE s.name = $1",
    )
    .bind(&fail_name)
    .fetch_one(pool.pool())
    .await
    .expect("hitung kategori yatim");
    assert_eq!(orphan_categories, 0);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

async fn create_template(addr: SocketAddr, token: &str, store_id: &str, payload: &Value) -> Reply {
    auth_post(
        addr,
        token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-templates"),
        payload,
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fin07_and_fin03a_use_other_without_premature_expense() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let token = register_and_login(addr, &owner_email).await;
    let store_id = create_store(addr, &token, category_store_id, "Toko FIN08 Integrasi").await;

    // 1) FIN-07 GET filter fixed + active memuat Other dan ID-nya bisa dipakai.
    let categories = auth_get(
        addr,
        &token,
        &format!(
            "/api/v1/stores/{store_id}/financial-categories\
             ?transactionType=expense&expenseType=fixed&isActive=true"
        ),
    );
    assert_eq!(categories.status, 200, "body={}", categories.body);
    let data = categories.json()["data"]
        .as_array()
        .expect("data kategori fixed")
        .clone();
    assert_eq!(data.len(), 1);
    let other = &data[0];
    assert_eq!(other["name"], "Other");
    assert_eq!(other["transactionType"], "expense");
    assert_eq!(other["expenseType"], "fixed");
    assert_eq!(other["isSystem"], true);
    assert_eq!(other["isActive"], true);
    assert_eq!(other["isDefault"], false);
    let other_id = other["id"].as_str().expect("id Other").to_owned();

    // Kategori sistem Other tidak dapat diubah/dinonaktifkan lewat FIN-07.
    for reply in [
        request(
            addr,
            "PATCH",
            &format!("/api/v1/stores/{store_id}/financial-categories/{other_id}"),
            &[("Authorization", &format!("Bearer {token}"))],
            Some(&json!({ "name": "Diubah" })),
        ),
        request(
            addr,
            "POST",
            &format!("/api/v1/stores/{store_id}/financial-categories/{other_id}/deactivate"),
            &[("Authorization", &format!("Bearer {token}"))],
            None,
        ),
    ] {
        assert_eq!(reply.status, 409, "body={}", reply.body);
        assert_eq!(reply.error_code(), "CONFLICT");
    }

    // 2) FIN-03A membuat template dengan kategori Other.
    let today = local_today(&pool).await;
    let template_reply = create_template(
        addr,
        &token,
        &store_id,
        &json!({
            "name": "Tagihan Air",
            "estimatedAmount": 250000,
            "expenseCategoryId": other_id,
            "cycleStartDate": today,
            "frequency": "monthly",
        }),
    )
    .await;
    assert_eq!(
        template_reply.status, 201,
        "create template: {}",
        template_reply.body
    );
    let template_json = template_reply.json();
    let template_id = template_json["id"]
        .as_str()
        .expect("template id")
        .to_owned();
    assert_eq!(template_json["expenseCategoryId"], other_id);

    let stored_category: String = sqlx::query_scalar(
        "SELECT expense_category_id::text FROM fixed_expense_templates \
         WHERE id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&template_id)
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("expense_category_id template tersimpan");
    assert_eq!(stored_category, other_id);

    // 3) Template belum mencatat expense transaksi/cash movement apa pun.
    assert_eq!(count_transactions(&pool, &store_id).await, 0);
    assert_eq!(count_cash_movements(&pool, &store_id).await, 0);

    // 4) Reminder terbentuk tetapi juga belum menjadi transaksi finansial.
    let reminders = auth_get(
        addr,
        &token,
        &format!("/api/v1/stores/{store_id}/fixed-expense-reminders"),
    );
    assert_eq!(reminders.status, 200, "body={}", reminders.body);
    let reminder_data = reminders.json()["data"]
        .as_array()
        .expect("data reminder")
        .clone();
    assert_eq!(reminder_data.len(), 1);
    let reminder_id = reminder_data[0]["id"]
        .as_str()
        .expect("reminder id")
        .to_owned();
    assert_eq!(reminder_data[0]["snapshotExpenseCategoryId"], other_id);
    assert_eq!(count_transactions(&pool, &store_id).await, 0);
    assert_eq!(count_cash_movements(&pool, &store_id).await, 0);

    // 5) Konfirmasi pembayaran membuat expense fixed + outflow atomik dengan
    //    kategori snapshot Other dari template.
    let account_id: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_accounts \
         WHERE store_id = $1::uuid AND is_default = true AND is_active = true",
    )
    .bind(&store_id)
    .fetch_one(pool.pool())
    .await
    .expect("akun default Kas");
    let confirmed = confirm_reminder(
        addr,
        &token,
        &store_id,
        &reminder_id,
        &json!({
            "actualAmount": 265000,
            "transactionDate": today,
            "description": "Bayar tagihan air",
            "accountId": account_id,
        }),
    )
    .await;
    assert_eq!(
        confirmed.status, 200,
        "confirm reminder: {}",
        confirmed.body
    );
    assert_eq!(confirmed.json()["status"], "confirmed");

    let transactions: Vec<(String, Option<String>, String, i64, String)> = sqlx::query_as(
        "SELECT source_type, expense_type, category_id::text, amount, status \
         FROM financial_transactions WHERE store_id = $1::uuid",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("transaksi hasil konfirmasi");
    assert_eq!(transactions.len(), 1);
    assert_eq!(transactions[0].0, "manual");
    assert_eq!(transactions[0].1.as_deref(), Some("fixed"));
    assert_eq!(transactions[0].2, other_id);
    assert_eq!(transactions[0].3, 265000);
    assert_eq!(transactions[0].4, "posted");

    let movements: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT direction, amount, account_id::text \
         FROM financial_cash_movements WHERE store_id = $1::uuid",
    )
    .bind(&store_id)
    .fetch_all(pool.pool())
    .await
    .expect("cash movement hasil konfirmasi");
    assert_eq!(movements.len(), 1);
    assert_eq!(movements[0].0, "outflow");
    assert_eq!(movements[0].1, 265000);
    assert_eq!(movements[0].2, account_id);

    cleanup_store(&pool, &store_id).await;
    cleanup_users(&pool, &prefix).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tenant_isolation_for_other_category() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let addr = server.addr;
    let category_store_id = category_id(&pool).await;
    let owner_a_email = format!("{prefix}-ownera@example.com");
    let owner_b_email = format!("{prefix}-ownerb@example.com");
    let token_a = register_and_login(addr, &owner_a_email).await;
    let token_b = register_and_login(addr, &owner_b_email).await;
    let store_a = create_store(addr, &token_a, category_store_id, "Toko FIN08 A").await;
    let store_b = create_store(addr, &token_b, category_store_id, "Toko FIN08 B").await;

    let other_a: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_categories \
         WHERE store_id = $1::uuid AND is_system = true AND name = 'Other'",
    )
    .bind(&store_a)
    .fetch_one(pool.pool())
    .await
    .expect("Other toko A");
    let other_b: String = sqlx::query_scalar(
        "SELECT id::text FROM financial_categories \
         WHERE store_id = $1::uuid AND is_system = true AND name = 'Other'",
    )
    .bind(&store_b)
    .fetch_one(pool.pool())
    .await
    .expect("Other toko B");
    assert_ne!(other_a, other_b);

    // Listing FIN-07 toko A hanya menampilkan Other miliknya.
    let list_a = auth_get(
        addr,
        &token_a,
        &format!(
            "/api/v1/stores/{store_a}/financial-categories\
             ?transactionType=expense&expenseType=fixed&isActive=true"
        ),
    );
    assert_eq!(list_a.status, 200, "body={}", list_a.body);
    let data_a = list_a.json()["data"].as_array().expect("data A").clone();
    assert_eq!(data_a.len(), 1);
    assert_eq!(data_a[0]["id"], other_a);
    assert_eq!(data_a[0]["storeId"], store_a);

    // Toko A tidak dapat membuat template dengan Other milik toko B.
    let today = local_today(&pool).await;
    let cross_template = create_template(
        addr,
        &token_a,
        &store_a,
        &json!({
            "name": "Lintas Toko",
            "estimatedAmount": 100000,
            "expenseCategoryId": other_b,
            "cycleStartDate": today,
            "frequency": "monthly",
        }),
    )
    .await;
    assert_eq!(cross_template.status, 400, "body={}", cross_template.body);
    assert_eq!(cross_template.error_code(), "VALIDATION_ERROR");

    // Toko B tetap dapat membuat template dengan Other miliknya.
    let own_template = create_template(
        addr,
        &token_b,
        &store_b,
        &json!({
            "name": "Tagihan B",
            "estimatedAmount": 100000,
            "expenseCategoryId": other_b,
            "cycleStartDate": today,
            "frequency": "monthly",
        }),
    )
    .await;
    assert_eq!(own_template.status, 201, "body={}", own_template.body);
    assert_eq!(own_template.json()["expenseCategoryId"], other_b);

    // Non-member tidak dapat membaca kategori toko lain.
    let non_member = auth_get(
        addr,
        &token_b,
        &format!("/api/v1/stores/{store_a}/financial-categories"),
    );
    assert_eq!(non_member.status, 404, "body={}", non_member.body);

    cleanup_store(&pool, &store_a).await;
    cleanup_store(&pool, &store_b).await;
    cleanup_users(&pool, &prefix).await;
}
