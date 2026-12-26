//! Integration test AXUM-06: auth & user management persisten di PostgreSQL.
//!
//! Aktif bila `TEST_DATABASE_URL` dan `TEST_DATABASE_SSL_ROOT_CERT` di-set
//! (wajib pada CI) dan database sudah dimigrasi (termasuk `0005_refresh_sessions.sql`).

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
use tech_league_backend::users::PlatformRole;

const JWT_SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "kata-sandi-kuat-06";

fn unique_prefix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("axum06-{tag}-{}-{nanos}", std::process::id())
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

fn refresh_cookie(reply: &Reply) -> String {
    let header = reply.headers.get("set-cookie").unwrap_or_else(|| {
        panic!(
            "Set-Cookie harus ada; status={} body={}",
            reply.status, reply.body
        )
    });
    assert!(header.contains("scm_refresh="), "cookie: {header}");
    assert!(header.contains("HttpOnly"), "cookie: {header}");
    assert!(header.contains("SameSite=Lax"), "cookie: {header}");
    assert!(header.contains("Path=/api/v1/auth"), "cookie: {header}");
    assert!(!header.contains("Secure"), "COOKIE_SECURE=false: {header}");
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

fn assert_no_secret_leak(reply: &Reply) {
    assert!(
        !reply.body.contains("$argon2") && !reply.body.contains(PASSWORD),
        "respons membocorkan password/hash: {}",
        reply.body
    );
}

async fn setup() -> Option<(TestServer, Arc<SqlxPool>, String)> {
    let (database_url, cert_path) = common::optional_test_database_tls("axum_postgres_auth")?;
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "axum_postgres_auth",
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

    let has_refresh: bool =
        sqlx::query_scalar::<_, bool>("SELECT to_regclass('public.refresh_sessions') IS NOT NULL")
            .fetch_one(pool.pool())
            .await
            .expect("cek tabel refresh_sessions");
    assert!(
        has_refresh,
        "tabel refresh_sessions belum ada; jalankan `cargo run --bin migrate` pada database test"
    );

    let state = AppState::from_config(&config, Arc::clone(&pool)).expect("AppState produksi");
    let server = TestServer::start(state);
    Some((server, pool, unique_prefix("flow")))
}

async fn db_user(pool: &SqlxPool, email: &str) -> (String, String, bool, String) {
    let row = sqlx::query(
        "SELECT id::text AS id, platform_role, is_active, password_hash \
         FROM users WHERE email = $1",
    )
    .bind(email)
    .fetch_one(pool.pool())
    .await
    .expect("pengguna harus tersimpan di PostgreSQL");
    (
        row.get("id"),
        row.get("platform_role"),
        row.get("is_active"),
        row.get("password_hash"),
    )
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

async fn cleanup_user(pool: &SqlxPool, email: &str) {
    let _ = sqlx::query("DELETE FROM users WHERE email = $1")
        .bind(email)
        .execute(pool.pool())
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn register_login_refresh_logout_flow_uses_postgresql() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let email = format!("{prefix}@example.com");

    let registered = register(server.addr, "Alief", &email);
    assert_eq!(registered.status, 201, "body: {}", registered.body);
    assert_no_secret_leak(&registered);
    let (user_id, role, active, password_hash) = db_user(&pool, &email).await;
    assert_eq!(role, "user");
    assert!(active);
    assert!(password_hash.starts_with("$argon2id$"));
    assert_ne!(password_hash, PASSWORD);

    // Duplikat case-insensitive ditolak 409.
    let duplicate = register(server.addr, "Lain", &email.to_uppercase());
    assert_eq!(duplicate.status, 409, "body: {}", duplicate.body);
    assert_eq!(duplicate.json()["error"]["code"], "CONFLICT");

    // Password salah dan email tidak dikenal sama-sama 401 generik.
    let wrong = login(server.addr, &email, "password-salah-sekali");
    let unknown = login(server.addr, "tidak-dikenal@example.com", PASSWORD);
    assert_eq!(wrong.status, 401);
    assert_eq!(unknown.status, 401);
    assert_eq!(wrong.json(), unknown.json());
    assert_no_secret_leak(&wrong);

    let logged_in = login(server.addr, &email, PASSWORD);
    assert_eq!(logged_in.status, 200, "body: {}", logged_in.body);
    assert_no_secret_leak(&logged_in);
    let login_body = logged_in.json();
    let access_token = login_body["accessToken"]
        .as_str()
        .expect("accessToken")
        .to_owned();
    assert_eq!(login_body["expiresIn"], 900);
    assert!(login_body.get("refreshToken").is_none());
    let verified = JwtService::new(JWT_SECRET.as_bytes().to_vec(), 900)
        .expect("JWT verifier")
        .verify(&access_token)
        .expect("access token valid");
    assert_eq!(verified.exp - verified.iat, 900);
    let cookie = refresh_cookie(&logged_in);
    let refresh_token = cookie_token(&cookie);
    assert_eq!(refresh_token.len(), 64);

    // Refresh session tersimpan sebagai hash, bukan token plaintext.
    let session_row = sqlx::query(
        "SELECT token_hash, revoked_at IS NULL AS not_revoked \
         FROM refresh_sessions WHERE user_id = $1::uuid",
    )
    .bind(&user_id)
    .fetch_one(pool.pool())
    .await
    .expect("refresh session harus tersimpan");
    let token_hash: String = session_row.get("token_hash");
    assert_eq!(token_hash, hash_session_token(&refresh_token));
    assert_ne!(token_hash, refresh_token);
    assert!(session_row.get::<bool, _>("not_revoked"));
    assert_eq!(active_session_count(&pool, &user_id).await, 1);

    // JWT dipakai untuk /auth/me; token rusak ditolak.
    let me = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &format!("Bearer {access_token}"))],
        None,
    );
    assert_eq!(me.status, 200, "body: {}", me.body);
    assert_eq!(me.json()["user"]["email"], email);
    let mut tampered = access_token.clone();
    tampered.push('x');
    let invalid_me = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &format!("Bearer {tampered}"))],
        None,
    );
    assert_eq!(invalid_me.status, 401);

    // JWT kedaluwarsa ditolak walaupun signature valid.
    let expired_issuer =
        JwtService::new(JWT_SECRET.as_bytes().to_vec(), 60).expect("JWT issuer test");
    let expired = expired_issuer
        .issue_user_at(&user_id, PlatformRole::User, unix_now() - 120)
        .expect("token kedaluwarsa");
    let expired_me = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &format!("Bearer {}", expired.token))],
        None,
    );
    assert_eq!(expired_me.status, 401, "body: {}", expired_me.body);
    assert_eq!(expired_me.json()["error"]["code"], "UNAUTHENTICATED");

    // Refresh merotasi token: token lama dicabut, token baru aktif.
    let refreshed = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &cookie)],
        None,
    );
    assert_eq!(refreshed.status, 200, "body: {}", refreshed.body);
    let refreshed_body = refreshed.json();
    assert_eq!(refreshed_body["expiresIn"], 900);
    let new_access = refreshed_body["accessToken"]
        .as_str()
        .expect("accessToken baru")
        .to_owned();
    assert_ne!(new_access, access_token);
    let new_cookie = refresh_cookie(&refreshed);
    assert_ne!(new_cookie, cookie);
    assert_eq!(active_session_count(&pool, &user_id).await, 1);

    let old_refresh = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &cookie)],
        None,
    );
    assert_eq!(old_refresh.status, 401, "body: {}", old_refresh.body);

    let me_new = request(
        server.addr,
        "GET",
        "/api/v1/auth/me",
        &[("Authorization", &format!("Bearer {new_access}"))],
        None,
    );
    assert_eq!(me_new.status, 200);

    // Logout mencabut refresh session aktif dan membersihkan cookie.
    let logout = request(
        server.addr,
        "POST",
        "/api/v1/auth/logout",
        &[
            ("Authorization", &format!("Bearer {new_access}")),
            ("Cookie", &new_cookie),
        ],
        None,
    );
    assert_eq!(logout.status, 204, "body: {}", logout.body);
    let cleared = logout
        .headers
        .get("set-cookie")
        .expect("Set-Cookie pembersih");
    assert!(cleared.contains("scm_refresh=;"));
    assert!(cleared.contains("Max-Age=0"));
    assert_eq!(active_session_count(&pool, &user_id).await, 0);

    // Logout tidak menghapus akun pengguna.
    let (still_id, still_role, still_active, _) = db_user(&pool, &email).await;
    assert_eq!(still_id, user_id);
    assert_eq!(still_role, "user");
    assert!(still_active);

    let anonymous_logout = request(
        server.addr,
        "POST",
        "/api/v1/auth/logout",
        &[("Cookie", &new_cookie)],
        None,
    );
    assert_eq!(anonymous_logout.status, 401);

    for cookie in [&cookie, &new_cookie] {
        let after_logout = request(
            server.addr,
            "POST",
            "/api/v1/auth/refresh",
            &[("Cookie", cookie)],
            None,
        );
        assert_eq!(after_logout.status, 401, "body: {}", after_logout.body);
    }
    let no_cookie = request(server.addr, "POST", "/api/v1/auth/refresh", &[], None);
    assert_eq!(no_cookie.status, 401);

    cleanup_user(&pool, &email).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inactive_account_cannot_login_or_refresh() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let email = format!("{prefix}@example.com");
    assert_eq!(register(server.addr, "Nonaktif", &email).status, 201);
    let (user_id, _, _, _) = db_user(&pool, &email).await;

    let logged_in = login(server.addr, &email, PASSWORD);
    assert_eq!(logged_in.status, 200, "body: {}", logged_in.body);
    let cookie = refresh_cookie(&logged_in);

    sqlx::query("UPDATE users SET is_active = false WHERE id = $1::uuid")
        .bind(&user_id)
        .execute(pool.pool())
        .await
        .expect("nonaktifkan pengguna");

    let login_inactive = login(server.addr, &email, PASSWORD);
    assert_eq!(login_inactive.status, 401, "body: {}", login_inactive.body);
    assert_eq!(
        login_inactive.json()["error"]["code"],
        "INVALID_CREDENTIALS"
    );

    let refresh_inactive = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &cookie)],
        None,
    );
    assert_eq!(
        refresh_inactive.status, 401,
        "body: {}",
        refresh_inactive.body
    );

    cleanup_user(&pool, &email).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_crud_uses_postgresql() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let admin_email = format!("{prefix}-admin@example.com");
    let password_hash = hash_password(PASSWORD).expect("hash admin");
    sqlx::query(
        "INSERT INTO users (full_name, email, password_hash, platform_role, is_active) \
         VALUES ('Admin Uji', $1, $2, 'admin', true)",
    )
    .bind(&admin_email)
    .bind(&password_hash)
    .execute(pool.pool())
    .await
    .expect("seed admin test");

    let admin_login = login(server.addr, &admin_email, PASSWORD);
    assert_eq!(admin_login.status, 200, "body: {}", admin_login.body);
    let admin_token = admin_login.json()["accessToken"]
        .as_str()
        .expect("token admin")
        .to_owned();

    let list = request(
        server.addr,
        "GET",
        &format!("/api/v1/users?search={prefix}"),
        &[("Authorization", &format!("Bearer {admin_token}"))],
        None,
    );
    assert_eq!(list.status, 200, "body: {}", list.body);
    assert_eq!(list.json()["total"], 1);
    assert_no_secret_leak(&list);

    let new_email = format!("{prefix}-staf@example.com");
    let created = request(
        server.addr,
        "POST",
        "/api/v1/users",
        &[("Authorization", &format!("Bearer {admin_token}"))],
        Some(&json!({
            "fullName": "Staf Baru",
            "email": new_email,
            "password": PASSWORD,
            "platformRole": "user",
        })),
    );
    assert_eq!(created.status, 201, "body: {}", created.body);
    let created_body = created.json();
    let created_id = created_body["user"]["id"]
        .as_str()
        .expect("id staf")
        .to_owned();
    assert_eq!(created_body["user"]["platformRole"], "user");

    let duplicate = request(
        server.addr,
        "POST",
        "/api/v1/users",
        &[("Authorization", &format!("Bearer {admin_token}"))],
        Some(&json!({
            "fullName": "Duplikat",
            "email": new_email,
            "password": PASSWORD,
        })),
    );
    assert_eq!(duplicate.status, 409, "body: {}", duplicate.body);

    let updated_email = format!("{prefix}-staf2@example.com");
    let updated = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/users/{created_id}"),
        &[("Authorization", &format!("Bearer {admin_token}"))],
        Some(&json!({
            "fullName": "Staf Diperbarui",
            "email": updated_email,
            "platformRole": "admin",
        })),
    );
    assert_eq!(updated.status, 200, "body: {}", updated.body);
    assert_eq!(updated.json()["user"]["fullName"], "Staf Diperbarui");
    assert_eq!(updated.json()["user"]["email"], updated_email);
    assert_eq!(updated.json()["user"]["platformRole"], "admin");
    let (_, role, active, _) = db_user(&pool, &updated_email).await;
    assert_eq!(role, "admin");
    assert!(active);

    let deleted = request(
        server.addr,
        "DELETE",
        &format!("/api/v1/users/{created_id}"),
        &[("Authorization", &format!("Bearer {admin_token}"))],
        None,
    );
    assert_eq!(deleted.status, 204, "body: {}", deleted.body);
    let login_deactivated = login(server.addr, &updated_email, PASSWORD);
    assert_eq!(login_deactivated.status, 401);

    cleanup_user(&pool, &admin_email).await;
    cleanup_user(&pool, &new_email).await;
    cleanup_user(&pool, &updated_email).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_refresh_allows_only_one_rotation() {
    let Some((server, pool, prefix)) = setup().await else {
        return;
    };
    let email = format!("{prefix}@example.com");
    assert_eq!(register(server.addr, "Konkuren", &email).status, 201);
    let (user_id, _, _, _) = db_user(&pool, &email).await;
    let logged_in = login(server.addr, &email, PASSWORD);
    assert_eq!(logged_in.status, 200, "body: {}", logged_in.body);
    let cookie = refresh_cookie(&logged_in);

    let addr = server.addr;
    let first_cookie = cookie.clone();
    let first = thread::spawn(move || {
        request(
            addr,
            "POST",
            "/api/v1/auth/refresh",
            &[("Cookie", &first_cookie)],
            None,
        )
    });
    let second_cookie = cookie.clone();
    let second = thread::spawn(move || {
        request(
            addr,
            "POST",
            "/api/v1/auth/refresh",
            &[("Cookie", &second_cookie)],
            None,
        )
    });
    let first_reply = first.join().expect("thread refresh pertama");
    let second_reply = second.join().expect("thread refresh kedua");
    let statuses = [first_reply.status, second_reply.status];
    assert!(
        statuses.contains(&200) && statuses.contains(&401),
        "hanya satu refresh yang boleh berhasil: {statuses:?}, body1={}, body2={}",
        first_reply.body,
        second_reply.body
    );
    assert_eq!(active_session_count(&pool, &user_id).await, 1);

    let reuse = request(
        server.addr,
        "POST",
        "/api/v1/auth/refresh",
        &[("Cookie", &cookie)],
        None,
    );
    assert_eq!(reuse.status, 401, "body: {}", reuse.body);

    cleanup_user(&pool, &email).await;
}
