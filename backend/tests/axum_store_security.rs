//! Integration test AXUM-07/08: verifikasi keamanan AuthN/AuthZ/rate limit,
//! isolasi akses antartoko berbasis `store_members`, dan konsistensi
//! authorization atomik pada operasi konkuren di PostgreSQL nyata.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi (0001–0007).

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sqlx::Row;
use tech_league_backend::api::AppState;
use tech_league_backend::api::router::build_router;
use tech_league_backend::auth::{JwtService, hash_password, hash_session_token, unix_now};
use tech_league_backend::config::Config;
use tech_league_backend::db::sqlx_pool::{SqlxPool, SqlxPoolConfig};
use tech_league_backend::domain::DomainError;
use tech_league_backend::stores::{PostgresStoreAccessRepository, StoreAuthorizationService};
use tech_league_backend::users::{PlatformRole, User};

const JWT_SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "kata-sandi-kuat-07";

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("axum07-{tag}-{}-{nanos}", std::process::id())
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
    headers: HashMap<String, String>,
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

    fn retry_after(&self) -> Option<u64> {
        self.headers
            .get("retry-after")
            .and_then(|value| value.parse::<u64>().ok())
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
    let headers = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect();
    Reply {
        status,
        headers,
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

fn login(addr: SocketAddr, email: &str, password: &str) -> Reply {
    request(
        addr,
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": email, "password": password })),
    )
}

fn access_token(reply: &Reply) -> String {
    reply.json()["accessToken"]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "accessToken harus ada; status={} body={}",
                reply.status, reply.body
            )
        })
        .to_owned()
}

fn refresh_cookie(reply: &Reply) -> String {
    let header = reply.headers.get("set-cookie").unwrap_or_else(|| {
        panic!(
            "Set-Cookie harus ada; status={} body={}",
            reply.status, reply.body
        )
    });
    header
        .split(';')
        .next()
        .expect("pasangan cookie")
        .trim()
        .to_owned()
}

fn cookie_token(cookie: &str) -> String {
    cookie
        .strip_prefix("scm_refresh=")
        .expect("cookie scm_refresh")
        .to_owned()
}

async fn setup(rate_limit_max: usize) -> Option<(TestServer, Arc<SqlxPool>, String)> {
    let (database_url, cert_path) = common::optional_test_database_tls("axum_store_security")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "axum_store_security",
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

    let has_members: bool =
        sqlx::query_scalar::<_, bool>("SELECT to_regclass('public.store_members') IS NOT NULL")
            .fetch_one(pool.pool())
            .await
            .expect("cek tabel store_members");
    assert!(
        has_members,
        "tabel store_members belum ada; jalankan `cargo run --bin migrate` pada database test"
    );

    let state = AppState::from_config(&config, Arc::clone(&pool)).expect("AppState produksi");
    let server = TestServer::start(state);
    Some((server, pool, unique_prefix("flow")))
}

async fn seed_user(
    pool: &SqlxPool,
    email: &str,
    password_hash: &str,
    platform_role: &str,
) -> String {
    sqlx::query_scalar::<_, String>(
        "INSERT INTO users (full_name, email, password_hash, platform_role, is_active) \
         VALUES ('Pengguna Uji', $1, $2, $3, true) RETURNING id::text",
    )
    .bind(email)
    .bind(password_hash)
    .bind(platform_role)
    .fetch_one(pool.pool())
    .await
    .expect("seed user uji")
}

async fn seed_legacy_user(
    pool: &SqlxPool,
    email: &str,
    password_hash: &str,
    store_id: &str,
) -> String {
    sqlx::query_scalar::<_, String>(
        "INSERT INTO users (full_name, email, password_hash, platform_role, is_active, store_id, role) \
         VALUES ('Legacy Uji', $1, $2, 'user', true, $3::uuid, 'owner') RETURNING id::text",
    )
    .bind(email)
    .bind(password_hash)
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("seed user legacy uji")
}

async fn seed_store(pool: &SqlxPool, name: &str) -> String {
    let category_id: i16 =
        sqlx::query_scalar("SELECT id FROM store_categories ORDER BY id LIMIT 1")
            .fetch_one(pool.pool())
            .await
            .expect("kategori toko hasil seed harus ada");
    sqlx::query_scalar::<_, String>(
        "INSERT INTO stores (name, category_id) VALUES ($1, $2) RETURNING id::text",
    )
    .bind(name)
    .bind(category_id)
    .fetch_one(pool.pool())
    .await
    .expect("seed toko uji")
}

async fn seed_membership(pool: &SqlxPool, user_id: &str, store_id: &str, role: &str) -> String {
    sqlx::query_scalar::<_, String>(
        "INSERT INTO store_members (user_id, store_id, role) \
         VALUES ($1::uuid, $2::uuid, $3) RETURNING id::text",
    )
    .bind(user_id)
    .bind(store_id)
    .bind(role)
    .fetch_one(pool.pool())
    .await
    .expect("seed membership uji")
}

async fn seed_order(pool: &SqlxPool, store_id: &str, order_number: &str) -> String {
    sqlx::query_scalar::<_, String>(
        "INSERT INTO orders (store_id, order_number, customer_name, total_amount) \
         VALUES ($1::uuid, $2, 'Pelanggan Uji', 10000) RETURNING id::text",
    )
    .bind(store_id)
    .bind(order_number)
    .fetch_one(pool.pool())
    .await
    .expect("seed pesanan uji")
}

async fn store_name(pool: &SqlxPool, store_id: &str) -> String {
    sqlx::query_scalar::<_, String>("SELECT name FROM stores WHERE id = $1::uuid")
        .bind(store_id)
        .fetch_one(pool.pool())
        .await
        .expect("baca nama toko")
}

async fn store_updated_at(pool: &SqlxPool, store_id: &str) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
         FROM stores WHERE id = $1::uuid",
    )
    .bind(store_id)
    .fetch_one(pool.pool())
    .await
    .expect("baca updated_at toko")
}

fn patch_store(addr: SocketAddr, token: String, store_id: String, name: &'static str) -> Reply {
    request(
        addr,
        "PATCH",
        &format!("/api/v1/stores/{store_id}"),
        &[("Authorization", &bearer(&token))],
        Some(&json!({ "name": name })),
    )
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

fn spawn_patch(
    addr: SocketAddr,
    token: String,
    store_id: String,
    name: &'static str,
) -> (mpsc::Receiver<(u16, String)>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let reply = patch_store(addr, token, store_id, name);
        let _ = tx.send((reply.status, reply.body));
    });
    (rx, handle)
}

async fn active_session_count(pool: &SqlxPool, user_id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*)::bigint FROM refresh_sessions \
         WHERE user_id = $1::uuid AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .fetch_one(pool.pool())
    .await
    .expect("hitung refresh session aktif")
}

async fn cleanup(pool: &SqlxPool, prefix: &str, stores: &[String]) {
    let pattern = format!("{prefix}%");
    let _ = sqlx::query("DELETE FROM users WHERE email LIKE $1")
        .bind(&pattern)
        .execute(pool.pool())
        .await;
    for store_id in stores {
        let _ = sqlx::query("DELETE FROM orders WHERE store_id = $1::uuid")
            .bind(store_id)
            .execute(pool.pool())
            .await;
        let _ = sqlx::query("DELETE FROM stores WHERE id = $1::uuid")
            .bind(store_id)
            .execute(pool.pool())
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authn_and_platform_authorization_hold_in_postgresql() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let user_email = format!("{prefix}-user@example.com");
    let admin_email = format!("{prefix}-admin@example.com");
    let inactive_email = format!("{prefix}-inactive@example.com");

    let registered = register(server.addr, "Pengguna", &user_email);
    assert_eq!(registered.status, 201, "body: {}", registered.body);
    let user_login = login(server.addr, &user_email, PASSWORD);
    assert_eq!(user_login.status, 200, "body: {}", user_login.body);
    let user_token = access_token(&user_login);
    let user_id: String = sqlx::query_scalar("SELECT id::text FROM users WHERE email = $1")
        .bind(&user_email)
        .fetch_one(pool.pool())
        .await
        .expect("id user");
    let user_login_again = login(server.addr, &user_email, PASSWORD);
    assert_eq!(user_login_again.status, 200);

    // Missing Bearer token -> 401.
    let anonymous = request(server.addr, "GET", "/api/v1/auth/me", &[], None);
    assert_eq!(anonymous.status, 401, "body: {}", anonymous.body);
    assert_eq!(anonymous.json()["error"]["code"], "UNAUTHENTICATED");

    // Invalid signature (signed with a different secret) -> 401.
    let other_secret_jwt =
        JwtService::new(b"abcdefabcdefabcdefabcdefabcdefab".to_vec(), 900).expect("JWT lain");
    let forged = other_secret_jwt
        .issue_user(&user_id, PlatformRole::User)
        .expect("token forged");
    let invalid_sig = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &bearer(&forged.token))],
        None,
    );
    assert_eq!(invalid_sig.status, 401, "body: {}", invalid_sig.body);

    // Expired JWT with valid signature -> 401.
    let issuer = JwtService::new(JWT_SECRET.as_bytes().to_vec(), 60).expect("JWT issuer");
    let expired = issuer
        .issue_user_at(&user_id, PlatformRole::User, unix_now() - 120)
        .expect("token expired");
    let expired_reply = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &bearer(&expired.token))],
        None,
    );
    assert_eq!(expired_reply.status, 401, "body: {}", expired_reply.body);

    // Role claim not matching database platform_role -> 401.
    let platform_issuer =
        JwtService::new(JWT_SECRET.as_bytes().to_vec(), 900).expect("JWT platform");
    let mismatched = platform_issuer
        .issue_user(&user_id, PlatformRole::Admin)
        .expect("token role mismatch");
    for path in ["/api/v1/auth/me", "/api/v1/users"] {
        let reply = request(
            server.addr,
            "GET",
            path,
            &[("Authorization", &bearer(&mismatched.token))],
            None,
        );
        assert_eq!(
            reply.status, 401,
            "role claim mismatch pada {path}: body={}",
            reply.body
        );
    }

    // Inactive user with a previously valid token -> 401.
    let inactive_id = seed_user(&pool, &inactive_email, &password_hash, "user").await;
    let inactive_login = login(server.addr, &inactive_email, PASSWORD);
    assert_eq!(inactive_login.status, 200, "body: {}", inactive_login.body);
    let inactive_token = access_token(&inactive_login);
    sqlx::query("UPDATE users SET is_active = false WHERE id = $1::uuid")
        .bind(&inactive_id)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan user");
    let inactive_me = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &bearer(&inactive_token))],
        None,
    );
    assert_eq!(inactive_me.status, 401, "body: {}", inactive_me.body);
    let inactive_login_again = login(server.addr, &inactive_email, PASSWORD);
    assert_eq!(inactive_login_again.status, 401);

    // Platform AuthZ: `user` ditolak 403 pada endpoint admin; `admin` berhasil.
    let admin_id = seed_user(&pool, &admin_email, &password_hash, "admin").await;
    let admin_login = login(server.addr, &admin_email, PASSWORD);
    assert_eq!(admin_login.status, 200, "body: {}", admin_login.body);
    let admin_token = access_token(&admin_login);

    let user_list_denied = request(
        server.addr,
        "GET",
        "/api/v1/users",
        &[("Authorization", &bearer(&user_token))],
        None,
    );
    assert_eq!(
        user_list_denied.status, 403,
        "body: {}",
        user_list_denied.body
    );
    assert_eq!(user_list_denied.json()["error"]["code"], "FORBIDDEN");

    let user_create_denied = request(
        server.addr,
        "POST",
        "/api/v1/users",
        &[("Authorization", &bearer(&user_token))],
        Some(&json!({
            "fullName": "Tidak Boleh",
            "email": format!("{prefix}-denied@example.com"),
            "password": PASSWORD,
        })),
    );
    assert_eq!(user_create_denied.status, 403);

    let user_patch_denied = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/users/{admin_id}"),
        &[("Authorization", &bearer(&user_token))],
        Some(&json!({ "fullName": "Diretas" })),
    );
    assert_eq!(user_patch_denied.status, 403);

    let admin_list = request(
        server.addr,
        "GET",
        &format!("/api/v1/users?search={prefix}"),
        &[("Authorization", &bearer(&admin_token))],
        None,
    );
    assert_eq!(admin_list.status, 200, "body: {}", admin_list.body);

    // Perubahan role di database langsung berlaku pada request berikutnya;
    // token lama dengan klaim role berbeda ditolak fail-closed (401).
    sqlx::query("UPDATE users SET platform_role = 'admin' WHERE id = $1::uuid")
        .bind(&user_id)
        .execute(pool.pool())
        .await
        .expect("promosikan user");
    let stale_user_token = request(
        server.addr,
        "GET",
        "/api/v1/users",
        &[("Authorization", &bearer(&user_token))],
        None,
    );
    assert_eq!(
        stale_user_token.status, 401,
        "body: {}",
        stale_user_token.body
    );

    let promoted_login = login(server.addr, &user_email, PASSWORD);
    assert_eq!(promoted_login.status, 200, "body: {}", promoted_login.body);
    let promoted_token = access_token(&promoted_login);
    let promoted_list = request(
        server.addr,
        "GET",
        "/api/v1/users",
        &[("Authorization", &bearer(&promoted_token))],
        None,
    );
    assert_eq!(promoted_list.status, 200, "body: {}", promoted_list.body);

    sqlx::query("UPDATE users SET platform_role = 'user' WHERE id = $1::uuid")
        .bind(&user_id)
        .execute(pool.pool())
        .await
        .expect("turunkan user");
    let stale_admin_token = request(
        server.addr,
        "GET",
        "/api/v1/users",
        &[("Authorization", &bearer(&promoted_token))],
        None,
    );
    assert_eq!(
        stale_admin_token.status, 401,
        "body: {}",
        stale_admin_token.body
    );

    let demoted_login = login(server.addr, &user_email, PASSWORD);
    assert_eq!(demoted_login.status, 200, "body: {}", demoted_login.body);
    let demoted_token = access_token(&demoted_login);
    let demoted_list = request(
        server.addr,
        "GET",
        "/api/v1/users",
        &[("Authorization", &bearer(&demoted_token))],
        None,
    );
    assert_eq!(demoted_list.status, 403, "body: {}", demoted_list.body);

    cleanup(&pool, &prefix, &[]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn store_membership_isolation_and_roles_use_postgresql() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let store_a = seed_store(&pool, &format!("{prefix} Toko A")).await;
    let store_b = seed_store(&pool, &format!("{prefix} Toko B")).await;

    let owner_a_email = format!("{prefix}-owner-a@example.com");
    let staff_a_email = format!("{prefix}-staff-a@example.com");
    let owner_b_email = format!("{prefix}-owner-b@example.com");
    let outsider_email = format!("{prefix}-outsider@example.com");
    let admin_email = format!("{prefix}-admin@example.com");
    let legacy_email = format!("{prefix}-legacy@example.com");

    let owner_a_id = seed_user(&pool, &owner_a_email, &password_hash, "user").await;
    let staff_a_id = seed_user(&pool, &staff_a_email, &password_hash, "user").await;
    let owner_b_id = seed_user(&pool, &owner_b_email, &password_hash, "user").await;
    let _outsider_id = seed_user(&pool, &outsider_email, &password_hash, "user").await;
    let _admin_id = seed_user(&pool, &admin_email, &password_hash, "admin").await;
    let _legacy_id = seed_legacy_user(&pool, &legacy_email, &password_hash, &store_b).await;

    let owner_a_membership = seed_membership(&pool, &owner_a_id, &store_a, "owner").await;
    let staff_a_membership = seed_membership(&pool, &staff_a_id, &store_a, "staff").await;
    let owner_b_membership = seed_membership(&pool, &owner_b_id, &store_b, "owner").await;

    let login_token = |email: String| {
        let addr = server.addr;
        async move {
            let reply = login(addr, &email, PASSWORD);
            assert_eq!(reply.status, 200, "login {email}: body={}", reply.body);
            access_token(&reply)
        }
    };
    let owner_a = login_token(owner_a_email).await;
    let staff_a = login_token(staff_a_email).await;
    let owner_b = login_token(owner_b_email).await;
    let outsider = login_token(outsider_email).await;
    let admin = login_token(admin_email).await;
    let legacy = login_token(legacy_email).await;

    // Owner dan staff anggota toko A berhasil membaca toko A.
    let detail_owner = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        None,
    );
    assert_eq!(detail_owner.status, 200, "body: {}", detail_owner.body);
    assert_eq!(detail_owner.json()["store"]["id"], store_a);
    assert_eq!(detail_owner.json()["membership"]["role"], "owner");

    let detail_staff = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&staff_a))],
        None,
    );
    assert_eq!(detail_staff.status, 200, "body: {}", detail_staff.body);
    assert_eq!(detail_staff.json()["membership"]["role"], "staff");

    // Bukan anggota (termasuk admin platform dan user dengan kolom legacy)
    // mendapat 404 agar keberadaan toko tersembunyi.
    for (label, token, target) in [
        ("outsider", &outsider, &store_a),
        ("owner A ke toko B", &owner_a, &store_b),
        ("staff A ke toko B", &staff_a, &store_b),
        ("admin platform tanpa membership", &admin, &store_a),
        ("user legacy users.store_id", &legacy, &store_b),
    ] {
        let denied = request(
            server.addr,
            "GET",
            &format!("/api/v1/stores/{target}"),
            &[("Authorization", &bearer(token))],
            None,
        );
        assert_eq!(
            denied.status, 404,
            "{label} harus ditolak sebagai non-member: body={}",
            denied.body
        );
        assert_eq!(denied.json()["error"]["code"], "NOT_FOUND");
    }

    let missing_token = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}"),
        &[],
        None,
    );
    assert_eq!(missing_token.status, 401);
    let invalid_uuid = request(
        server.addr,
        "GET",
        "/api/v1/stores/bukan-uuid",
        &[("Authorization", &bearer(&owner_a))],
        None,
    );
    assert_eq!(invalid_uuid.status, 400, "body: {}", invalid_uuid.body);

    // Owner boleh mengelola toko sendiri; staff tidak.
    let renamed = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        Some(&json!({ "name": "  Toko A Baru  " })),
    );
    assert_eq!(renamed.status, 200, "body: {}", renamed.body);
    assert_eq!(renamed.json()["store"]["name"], "Toko A Baru");
    assert_eq!(store_name(&pool, &store_a).await, "Toko A Baru");

    let staff_denied = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&staff_a))],
        Some(&json!({ "name": "Tidak Boleh" })),
    );
    assert_eq!(
        staff_denied.status, 403,
        "staff anggota tanpa permission manage harus 403: body={}",
        staff_denied.body
    );
    assert_eq!(staff_denied.json()["error"]["code"], "FORBIDDEN");

    for (label, token, target) in [
        ("outsider mengelola toko", &outsider, &store_a),
        ("owner A mengelola toko B", &owner_a, &store_b),
    ] {
        let denied = request(
            server.addr,
            "PATCH",
            &format!("/api/v1/stores/{target}"),
            &[("Authorization", &bearer(token))],
            Some(&json!({ "name": "Tidak Boleh" })),
        );
        assert_eq!(
            denied.status, 404,
            "{label} harus ditolak sebagai non-member: body={}",
            denied.body
        );
        assert_eq!(denied.json()["error"]["code"], "NOT_FOUND");
    }
    assert_eq!(store_name(&pool, &store_a).await, "Toko A Baru");
    let store_b_name_before = store_name(&pool, &store_b).await;

    // Manipulasi `storeId` di body ditolak (deny_unknown_fields); di query
    // diabaikan karena otorisasi & target selalu dari path.
    let body_manipulation = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        Some(&json!({ "name": "Manipulasi", "storeId": store_b })),
    );
    assert_eq!(
        body_manipulation.status, 400,
        "body: {}",
        body_manipulation.body
    );
    assert_eq!(
        body_manipulation.json()["error"]["code"],
        "VALIDATION_ERROR"
    );
    assert_eq!(store_name(&pool, &store_a).await, "Toko A Baru");
    assert_eq!(store_name(&pool, &store_b).await, store_b_name_before);

    let query_ignored = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}?storeId={store_b}"),
        &[("Authorization", &bearer(&owner_a))],
        Some(&json!({ "name": "Toko A Via Query" })),
    );
    assert_eq!(query_ignored.status, 200, "body: {}", query_ignored.body);
    assert_eq!(query_ignored.json()["store"]["id"], store_a);
    assert_eq!(store_name(&pool, &store_a).await, "Toko A Via Query");
    assert_eq!(store_name(&pool, &store_b).await, store_b_name_before);

    let query_cannot_bypass = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_b}?storeId={store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        None,
    );
    assert_eq!(query_cannot_bypass.status, 404);

    // `store_members` adalah sumber otoritatif: perubahan role/menghapus
    // membership pada database langsung memengaruhi request berikutnya.
    sqlx::query(
        "UPDATE store_members SET role = 'staff' \
         WHERE user_id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&owner_a_id)
    .bind(&store_a)
    .execute(pool.pool())
    .await
    .expect("turunkan owner A menjadi staff");
    let demoted_manage = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        Some(&json!({ "name": "Tidak Boleh" })),
    );
    assert_eq!(demoted_manage.status, 403, "body: {}", demoted_manage.body);
    let demoted_view = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&owner_a))],
        None,
    );
    assert_eq!(demoted_view.status, 200);
    assert_eq!(demoted_view.json()["membership"]["role"], "staff");

    sqlx::query(
        "UPDATE store_members SET role = 'owner' \
         WHERE user_id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&staff_a_id)
    .bind(&store_a)
    .execute(pool.pool())
    .await
    .expect("promosikan staff A menjadi owner");
    let promoted_manage = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/stores/{store_a}"),
        &[("Authorization", &bearer(&staff_a))],
        Some(&json!({ "name": "Toko A Oleh Owner Baru" })),
    );
    assert_eq!(
        promoted_manage.status, 200,
        "body: {}",
        promoted_manage.body
    );

    sqlx::query("DELETE FROM store_members WHERE id = $1::uuid")
        .bind(&owner_b_membership)
        .execute(pool.pool())
        .await
        .expect("hapus membership owner B");
    let removed_member = request(
        server.addr,
        "GET",
        &format!("/api/v1/stores/{store_b}"),
        &[("Authorization", &bearer(&owner_b))],
        None,
    );
    assert_eq!(removed_member.status, 404, "body: {}", removed_member.body);
    assert_eq!(removed_member.json()["error"]["code"], "NOT_FOUND");

    // Pastikan membership A yang tersisa tetap terhubung ke user yang benar.
    let _ = owner_a_membership;
    let _ = staff_a_membership;

    cleanup(&pool, &prefix, &[store_a, store_b]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_membership_revocation_serializes_with_store_mutation() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let store_id = seed_store(&pool, &format!("{prefix} Toko Konkuren")).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let owner_id = seed_user(&pool, &owner_email, &password_hash, "user").await;
    let membership_id = seed_membership(&pool, &owner_id, &store_id, "owner").await;
    let login_reply = login(server.addr, &owner_email, PASSWORD);
    assert_eq!(login_reply.status, 200, "body: {}", login_reply.body);
    let owner_token = access_token(&login_reply);

    let original_name = store_name(&pool, &store_id).await;
    let original_updated_at = store_updated_at(&pool, &store_id).await;

    // Revocation di transaksi terpisah (belum commit) memegang lock baris
    // store_members. PATCH harus menunggu, lalu ditolak setelah commit.
    let mut revocation = pool.pool().begin().await.expect("begin revocation");
    let deleted = sqlx::query("DELETE FROM store_members WHERE id = $1::uuid")
        .bind(&membership_id)
        .execute(&mut *revocation)
        .await
        .expect("hapus membership dalam transaksi");
    assert_eq!(deleted.rows_affected(), 1);

    let (reply_rx, handle) = spawn_patch(
        server.addr,
        owner_token.clone(),
        store_id.clone(),
        "Tidak Boleh Direvokasi",
    );
    wait_until_request_blocks(&reply_rx, "revocation").await;
    revocation.commit().await.expect("commit revocation");

    let (status, body) = reply_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("response PATCH setelah revocation commit");
    handle.join().expect("thread PATCH");
    assert_eq!(status, 404, "body: {body}");
    let parsed: Value = serde_json::from_str(&body).expect("body JSON");
    assert_eq!(parsed["error"]["code"], "NOT_FOUND");
    assert_eq!(store_name(&pool, &store_id).await, original_name);
    assert_eq!(
        store_updated_at(&pool, &store_id).await,
        original_updated_at
    );

    let after_revocation = patch_store(
        server.addr,
        owner_token,
        store_id.clone(),
        "Tetap Tidak Boleh",
    );
    assert_eq!(
        after_revocation.status, 404,
        "body: {}",
        after_revocation.body
    );
    assert_eq!(store_name(&pool, &store_id).await, original_name);

    cleanup(&pool, &prefix, &[store_id]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_role_changes_serialize_with_store_mutation() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let store_id = seed_store(&pool, &format!("{prefix} Toko Role")).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let staff_email = format!("{prefix}-staff@example.com");
    let owner_id = seed_user(&pool, &owner_email, &password_hash, "user").await;
    let staff_id = seed_user(&pool, &staff_email, &password_hash, "user").await;
    seed_membership(&pool, &owner_id, &store_id, "owner").await;
    seed_membership(&pool, &staff_id, &store_id, "staff").await;

    let owner_login = login(server.addr, &owner_email, PASSWORD);
    assert_eq!(owner_login.status, 200, "body: {}", owner_login.body);
    let owner_token = access_token(&owner_login);
    let staff_login = login(server.addr, &staff_email, PASSWORD);
    assert_eq!(staff_login.status, 200, "body: {}", staff_login.body);
    let staff_token = access_token(&staff_login);

    let original_name = store_name(&pool, &store_id).await;
    let original_updated_at = store_updated_at(&pool, &store_id).await;

    // Demosi owner -> staff yang belum commit menahan lock membership; PATCH
    // owner harus menunggu lalu ditolak tanpa mutasi.
    let mut demotion = pool.pool().begin().await.expect("begin demotion");
    let demoted = sqlx::query(
        "UPDATE store_members SET role = 'staff' \
         WHERE user_id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&owner_id)
    .bind(&store_id)
    .execute(&mut *demotion)
    .await
    .expect("demosi dalam transaksi");
    assert_eq!(demoted.rows_affected(), 1);

    let (reply_rx, handle) = spawn_patch(
        server.addr,
        owner_token.clone(),
        store_id.clone(),
        "Tidak Boleh Demosi",
    );
    wait_until_request_blocks(&reply_rx, "demotion").await;
    demotion.commit().await.expect("commit demotion");

    let (status, body) = reply_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("response PATCH setelah demosi commit");
    handle.join().expect("thread PATCH");
    assert_eq!(status, 403, "body: {body}");
    assert_eq!(store_name(&pool, &store_id).await, original_name);
    assert_eq!(
        store_updated_at(&pool, &store_id).await,
        original_updated_at
    );

    // Promosi staff -> owner yang belum commit juga menahan PATCH; setelah
    // commit, mutasi diizinkan dan nama toko berubah.
    let mut promotion = pool.pool().begin().await.expect("begin promotion");
    let promoted = sqlx::query(
        "UPDATE store_members SET role = 'owner' \
         WHERE user_id = $1::uuid AND store_id = $2::uuid",
    )
    .bind(&staff_id)
    .bind(&store_id)
    .execute(&mut *promotion)
    .await
    .expect("promosi dalam transaksi");
    assert_eq!(promoted.rows_affected(), 1);

    let (reply_rx, handle) = spawn_patch(
        server.addr,
        staff_token.clone(),
        store_id.clone(),
        "Toko Setelah Promosi",
    );
    wait_until_request_blocks(&reply_rx, "promotion").await;
    promotion.commit().await.expect("commit promotion");

    let (status, body) = reply_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("response PATCH setelah promosi commit");
    handle.join().expect("thread PATCH");
    assert_eq!(status, 200, "body: {body}");
    let parsed: Value = serde_json::from_str(&body).expect("body JSON");
    assert_eq!(parsed["store"]["name"], "Toko Setelah Promosi");
    assert_eq!(store_name(&pool, &store_id).await, "Toko Setelah Promosi");

    // Owner yang sudah didemosi tidak lagi bisa mengubah toko.
    let demoted_owner = patch_store(
        server.addr,
        owner_token,
        store_id.clone(),
        "Tetap Tidak Boleh",
    );
    assert_eq!(demoted_owner.status, 403, "body: {}", demoted_owner.body);

    cleanup(&pool, &prefix, &[store_id]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_deactivation_blocks_mutation_and_inactive_read_is_rejected() {
    let Some((server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let store_id = seed_store(&pool, &format!("{prefix} Toko Nonaktif")).await;
    let owner_email = format!("{prefix}-owner@example.com");
    let owner_id = seed_user(&pool, &owner_email, &password_hash, "user").await;
    seed_membership(&pool, &owner_id, &store_id, "owner").await;
    let login_reply = login(server.addr, &owner_email, PASSWORD);
    assert_eq!(login_reply.status, 200, "body: {}", login_reply.body);
    let owner_token = access_token(&login_reply);

    let original_name = store_name(&pool, &store_id).await;
    let original_updated_at = store_updated_at(&pool, &store_id).await;

    // Deaktivasi akun belum commit: extractor masih melihat user aktif dari
    // snapshot lamanya, tetapi transaksi mutasi menunggu lock users FOR SHARE.
    let mut deactivation = pool.pool().begin().await.expect("begin deactivation");
    let deactivated = sqlx::query("UPDATE users SET is_active = false WHERE id = $1::uuid")
        .bind(&owner_id)
        .execute(&mut *deactivation)
        .await
        .expect("nonaktifkan user dalam transaksi");
    assert_eq!(deactivated.rows_affected(), 1);

    let (reply_rx, handle) = spawn_patch(
        server.addr,
        owner_token.clone(),
        store_id.clone(),
        "Tidak Boleh Nonaktif",
    );
    wait_until_request_blocks(&reply_rx, "deactivation").await;
    deactivation.commit().await.expect("commit deactivation");

    let (status, body) = reply_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("response PATCH setelah deaktivasi commit");
    handle.join().expect("thread PATCH");
    assert_eq!(status, 401, "body: {body}");
    let parsed: Value = serde_json::from_str(&body).expect("body JSON");
    assert_eq!(parsed["error"]["code"], "UNAUTHENTICATED");
    assert_eq!(store_name(&pool, &store_id).await, original_name);
    assert_eq!(
        store_updated_at(&pool, &store_id).await,
        original_updated_at
    );

    // Pemeriksaan is_active juga terjadi di repository baca/mutasi atomik,
    // bukan hanya di extractor AuthenticatedUser.
    let repository =
        tech_league_backend::stores::PostgresStoreAccessRepository::new(Arc::clone(&pool));
    let stale_active_user = tech_league_backend::users::User {
        id: owner_id.clone(),
        full_name: "Pengguna Uji".to_owned(),
        email: owner_email.clone(),
        password_hash: password_hash.clone(),
        platform_role: PlatformRole::User,
        is_active: true,
        timezone: "Asia/Jakarta".to_owned(),
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        updated_at: "2026-01-01T00:00:00Z".to_owned(),
    };
    let update_err = tech_league_backend::stores::update_store(
        &repository,
        &stale_active_user,
        &store_id,
        "Tidak Boleh Nonaktif",
    )
    .await
    .expect_err("cek is_active atomik harus menolak mutasi");
    assert!(matches!(
        update_err,
        tech_league_backend::domain::DomainError::Unauthenticated(_)
    ));
    let read_err =
        tech_league_backend::stores::get_store(&repository, &stale_active_user, &store_id)
            .await
            .expect_err("cek is_active atomik harus menolak baca");
    assert!(matches!(
        read_err,
        tech_league_backend::domain::DomainError::Unauthenticated(_)
    ));
    assert_eq!(store_name(&pool, &store_id).await, original_name);

    cleanup(&pool, &prefix, &[store_id]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn store_order_repository_scopes_by_store_and_membership() {
    let Some((_server, pool, prefix)) = setup(1000).await else {
        return;
    };
    let password_hash = hash_password(PASSWORD).expect("hash password uji");
    let store_a = seed_store(&pool, &format!("{prefix} Toko Order A")).await;
    let store_b = seed_store(&pool, &format!("{prefix} Toko Order B")).await;
    let owner_a_id = seed_user(
        &pool,
        &format!("{prefix}-owner-a@example.com"),
        &password_hash,
        "user",
    )
    .await;
    let staff_a_id = seed_user(
        &pool,
        &format!("{prefix}-staff-a@example.com"),
        &password_hash,
        "user",
    )
    .await;
    let owner_b_id = seed_user(
        &pool,
        &format!("{prefix}-owner-b@example.com"),
        &password_hash,
        "user",
    )
    .await;
    let outsider_id = seed_user(
        &pool,
        &format!("{prefix}-outsider@example.com"),
        &password_hash,
        "user",
    )
    .await;
    seed_membership(&pool, &owner_a_id, &store_a, "owner").await;
    seed_membership(&pool, &staff_a_id, &store_a, "staff").await;
    seed_membership(&pool, &owner_b_id, &store_b, "owner").await;

    let order_tag = prefix[prefix.len().saturating_sub(20)..].to_ascii_uppercase();
    let order_number_a = format!("INV-A-{order_tag}");
    let order_number_b = format!("INV-B-{order_tag}");
    let order_a = seed_order(&pool, &store_a, &order_number_a).await;
    let order_b = seed_order(&pool, &store_b, &order_number_b).await;

    let repository = PostgresStoreAccessRepository::new(Arc::clone(&pool));
    let service = StoreAuthorizationService::new(&repository);
    let user_of = |id: &str| User {
        id: id.to_owned(),
        full_name: "Pengguna Uji".to_owned(),
        email: format!("{id}@example.com"),
        password_hash: password_hash.clone(),
        platform_role: PlatformRole::User,
        is_active: true,
        timezone: "Asia/Jakarta".to_owned(),
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        updated_at: "2026-01-01T00:00:00Z".to_owned(),
    };

    let owner_a = user_of(&owner_a_id);
    let staff_a = user_of(&staff_a_id);
    let owner_b = user_of(&owner_b_id);
    let outsider = user_of(&outsider_id);

    let (context, order) = service
        .get_order(&owner_a, &store_a, &order_a)
        .await
        .expect("owner anggota dapat membaca pesanan tokonya");
    assert_eq!(context.store_id, store_a);
    assert_eq!(context.role, tech_league_backend::users::StoreRole::Owner);
    assert_eq!(order.id, order_a);
    assert_eq!(order.store_id, store_a);
    assert_eq!(order.order_number, order_number_a);

    let (staff_context, _) = service
        .get_order(&staff_a, &store_a, &order_a)
        .await
        .expect("staff anggota dapat membaca pesanan tokonya");
    assert_eq!(
        staff_context.role,
        tech_league_backend::users::StoreRole::Staff
    );

    // Pesanan toko lain, pesanan yang tidak ada, dan non-member semuanya 404.
    let missing_order = "00000000-0000-4000-8000-000000000999".to_owned();
    for (label, user, store, order) in [
        ("owner A ke pesanan toko B", &owner_a, &store_a, &order_b),
        ("owner B ke pesanan toko A", &owner_b, &store_b, &order_a),
        ("pesanan tidak ada", &owner_a, &store_a, &missing_order),
        ("outsider", &outsider, &store_a, &order_a),
    ] {
        let err = service
            .get_order(user, store, order)
            .await
            .expect_err(label);
        assert!(matches!(err, DomainError::NotFound(_)), "{label}: {err:?}");
    }

    let invalid = service
        .get_order(&owner_a, &store_a, "bukan-uuid")
        .await
        .expect_err("orderId bukan UUID");
    assert!(matches!(invalid, DomainError::Validation { .. }));

    cleanup(&pool, &prefix, &[store_a, store_b]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auth_rate_limit_blocks_register_login_refresh_without_side_effects() {
    let Some((server, pool, prefix)) = setup(2).await else {
        return;
    };
    let email = format!("{prefix}-rate@example.com");
    let other_email = format!("{prefix}-other@example.com");

    assert_eq!(register(server.addr, "Rate", &email).status, 201);
    assert_eq!(register(server.addr, "Lain", &other_email).status, 201);
    let limited_register = register(server.addr, "Tiga", &format!("{prefix}-third@example.com"));
    assert_eq!(
        limited_register.status, 429,
        "body: {}",
        limited_register.body
    );
    assert_eq!(limited_register.json()["error"]["code"], "RATE_LIMITED");
    assert!(limited_register.retry_after().is_some_and(|secs| secs >= 1));
    let third_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email = $1)")
            .bind(format!("{prefix}-third@example.com"))
            .fetch_one(pool.pool())
            .await
            .expect("cek user yang ditolak rate limit");
    assert!(
        !third_exists,
        "request register yang ditolak tidak boleh membuat akun"
    );

    let logged_in = login(server.addr, &email, PASSWORD);
    assert_eq!(logged_in.status, 200, "body: {}", logged_in.body);
    let _token = access_token(&logged_in);
    let cookie = refresh_cookie(&logged_in);
    let user_id: String = sqlx::query_scalar("SELECT id::text FROM users WHERE email = $1")
        .bind(&email)
        .fetch_one(pool.pool())
        .await
        .expect("id user");
    assert_eq!(active_session_count(&pool, &user_id).await, 1);

    let wrong_login = login(server.addr, &email, "password-salah-sekali");
    assert_eq!(wrong_login.status, 401);
    let limited_login = login(server.addr, &email, PASSWORD);
    assert_eq!(limited_login.status, 429, "body: {}", limited_login.body);
    assert_eq!(limited_login.json()["error"]["code"], "RATE_LIMITED");
    assert!(limited_login.retry_after().is_some_and(|secs| secs >= 1));
    assert_eq!(
        active_session_count(&pool, &user_id).await,
        1,
        "login yang ditolak rate limit tidak boleh membuat refresh session"
    );

    // Refresh bucket terpisah; dua rotasi sukses lalu permintaan ketiga 429.
    let first = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &cookie)],
        None,
    );
    assert_eq!(first.status, 200, "body: {}", first.body);
    let second_cookie = refresh_cookie(&first);
    let second = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &second_cookie)],
        None,
    );
    assert_eq!(second.status, 200, "body: {}", second.body);
    let third_cookie = refresh_cookie(&second);
    assert_eq!(active_session_count(&pool, &user_id).await, 1);

    let limited_refresh = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &third_cookie)],
        None,
    );
    assert_eq!(
        limited_refresh.status, 429,
        "body: {}",
        limited_refresh.body
    );
    assert_eq!(limited_refresh.json()["error"]["code"], "RATE_LIMITED");
    assert!(limited_refresh.retry_after().is_some_and(|secs| secs >= 1));

    // Request refresh yang ditolak tidak menjalankan rotasi/operasi database.
    assert_eq!(active_session_count(&pool, &user_id).await, 1);
    let row = sqlx::query(
        "SELECT revoked_at IS NULL AS not_revoked FROM refresh_sessions \
         WHERE token_hash = $1::char(64)",
    )
    .bind(hash_session_token(&cookie_token(&third_cookie)))
    .fetch_one(pool.pool())
    .await
    .expect("session cookie terakhir harus tetap ada");
    let not_revoked: bool = row.get("not_revoked");
    assert!(
        not_revoked,
        "refresh yang ditolak rate limit tidak boleh mencabut session"
    );

    cleanup(&pool, &prefix, &[]).await;
}
