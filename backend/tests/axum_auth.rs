//! Integration test HTTP untuk route Axum `/api/v1/auth/*` dan `/api/v1/users/*` (AXUM-03).
//!
//! Repository pengguna in-memory; test ini tidak mengklaim koneksi database.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tech_league_backend::api::AppState;
use tech_league_backend::api::router::build_router;
use tech_league_backend::auth::{JwtService, hash_password};
use tech_league_backend::users::{InMemoryUserRepository, PlatformRole, User};

const UNREACHABLE_DB: &str = "postgres://postgres@127.0.0.1:1/toko";
const TEST_SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";
const ADMIN_EMAIL: &str = "admin@example.com";
const ADMIN_PASSWORD: &str = "admin-password-kuat";
const ADMIN_ID: &str = "00000000-0000-4000-8000-000000000001";
const PASSWORD: &str = "kata-sandi-kuat";

fn seeded_state(max_attempts: usize) -> AppState {
    let jwt = JwtService::new(TEST_SECRET.to_vec(), 3600).expect("JWT test");
    let repo = Arc::new(InMemoryUserRepository::new());
    repo.insert(User {
        id: ADMIN_ID.to_owned(),
        full_name: "Admin".to_owned(),
        email: ADMIN_EMAIL.to_owned(),
        password_hash: hash_password(ADMIN_PASSWORD).expect("hash admin"),
        platform_role: PlatformRole::Admin,
        is_active: true,
        timezone: "Asia/Jakarta".to_owned(),
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        updated_at: "2026-01-01T00:00:00Z".to_owned(),
    });
    AppState::new(UNREACHABLE_DB, jwt)
        .with_user_repository(repo)
        .with_rate_limit(max_attempts, Duration::from_secs(60))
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
    token: Option<&str>,
    body: Option<&Value>,
) -> Reply {
    let payload = body.map(Value::to_string);
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(token) = token {
        raw.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(payload) = &payload {
        raw.push_str("Content-Type: application/json\r\n");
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

fn register(addr: SocketAddr, name: &str, email: &str) -> Reply {
    request(
        addr,
        "POST",
        "/api/v1/auth/register",
        None,
        Some(&json!({
            "fullName": name,
            "email": email,
            "password": PASSWORD,
        })),
    )
}

fn request_with_auth_header(addr: SocketAddr, path: &str, authorization: &str) -> Reply {
    let raw = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAuthorization: {authorization}\r\nContent-Length: 0\r\n\r\n"
    );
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

fn login(addr: SocketAddr, email: &str, password: &str) -> Reply {
    request(
        addr,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(&json!({ "email": email, "password": password })),
    )
}

fn admin_token(addr: SocketAddr) -> String {
    let reply = login(addr, ADMIN_EMAIL, ADMIN_PASSWORD);
    assert_eq!(reply.status, 200, "body: {}", reply.body);
    reply.json()["accessToken"]
        .as_str()
        .expect("accessToken")
        .to_owned()
}

fn assert_no_secret_leak(reply: &Reply) {
    assert!(
        !reply.body.contains("password") && !reply.body.contains("$argon2"),
        "respons membocorkan password/hash: {}",
        reply.body
    );
}

#[test]
fn register_is_public_forces_user_role_and_rejects_duplicate() {
    let server = TestServer::start(seeded_state(10));

    // Field privilege dari client ditolak.
    for privilege_field in ["role", "platformRole", "isAdmin"] {
        let mut payload = json!({
            "fullName": "Alief",
            "email": "alief@example.com",
            "password": PASSWORD,
        });
        payload[privilege_field] = json!("admin");
        let with_role = request(
            server.addr,
            "POST",
            "/api/v1/auth/register",
            None,
            Some(&payload),
        );
        assert_eq!(with_role.status, 400, "body: {}", with_role.body);
        assert_eq!(with_role.json()["error"]["code"], "VALIDATION_ERROR");
    }

    // Input tidak valid ditolak.
    let invalid = register(server.addr, "Alief", "bukan-email");
    assert_eq!(invalid.status, 400, "body: {}", invalid.body);
    assert_eq!(
        invalid.json()["error"]["fields"]["email"],
        "Format email tidak valid."
    );

    let ok = register(server.addr, "Alief", "Alief@Example.com");
    assert_eq!(ok.status, 201, "body: {}", ok.body);
    let body = ok.json();
    assert_eq!(body["message"], "Registrasi berhasil.");
    assert_eq!(body["user"]["fullName"], "Alief");
    assert_eq!(body["user"]["email"], "alief@example.com");
    assert_eq!(body["user"]["platformRole"], "user");
    assert_eq!(body["user"]["isActive"], true);
    assert!(body["user"]["createdAt"].is_string());
    assert!(body["user"]["updatedAt"].is_string());
    assert_no_secret_leak(&ok);

    // Alias `name` tetap diterima pada request.
    let alias = request(
        server.addr,
        "POST",
        "/api/v1/auth/register",
        None,
        Some(&json!({
            "name": "Alias",
            "email": "alias@example.com",
            "password": PASSWORD,
        })),
    );
    assert_eq!(alias.status, 201, "body: {}", alias.body);
    assert_eq!(alias.json()["user"]["fullName"], "Alias");

    let duplicate = register(server.addr, "Lain", "alief@example.com");
    assert_eq!(duplicate.status, 409, "body: {}", duplicate.body);
    assert_eq!(duplicate.json()["error"]["code"], "CONFLICT");
}

#[test]
fn login_me_and_logout_flow() {
    let server = TestServer::start(seeded_state(10));
    assert_eq!(
        register(server.addr, "Alief", "alief@example.com").status,
        201
    );

    let wrong_password = login(server.addr, "alief@example.com", "salah-sekali");
    let unknown_email = login(server.addr, "tidak-ada@example.com", PASSWORD);
    assert_eq!(wrong_password.status, 401);
    assert_eq!(unknown_email.status, 401);
    assert_eq!(
        wrong_password.json(),
        unknown_email.json(),
        "respons login harus generik"
    );
    assert_eq!(
        wrong_password.json()["error"]["code"],
        "INVALID_CREDENTIALS"
    );

    let ok = login(server.addr, "ALIEF@example.com", PASSWORD);
    assert_eq!(ok.status, 200, "body: {}", ok.body);
    let body = ok.json();
    let token = body["accessToken"]
        .as_str()
        .expect("accessToken")
        .to_owned();
    assert_eq!(body["tokenType"], "Bearer");
    assert_eq!(body["expiresIn"], 3600);
    assert_eq!(body["user"]["email"], "alief@example.com");
    assert_no_secret_leak(&ok);

    let me = request(server.addr, "GET", "/api/v1/auth/me", Some(&token), None);
    assert_eq!(me.status, 200, "body: {}", me.body);
    assert_eq!(me.json()["user"]["email"], "alief@example.com");
    assert_eq!(me.json()["user"]["platformRole"], "user");
    assert_no_secret_leak(&me);

    let anonymous = request(server.addr, "GET", "/api/v1/auth/me", None, None);
    assert_eq!(anonymous.status, 401);
    assert_eq!(anonymous.json()["error"]["code"], "UNAUTHENTICATED");

    let mut tampered = token.clone();
    tampered.push('x');
    let invalid = request(server.addr, "GET", "/api/v1/auth/me", Some(&tampered), None);
    assert_eq!(invalid.status, 401);

    let logout = request(
        server.addr,
        "POST",
        "/api/v1/auth/logout",
        Some(&token),
        None,
    );
    assert_eq!(logout.status, 204);
    let logout_anonymous = request(server.addr, "POST", "/api/v1/auth/logout", None, None);
    assert_eq!(logout_anonymous.status, 401);
}

#[test]
fn user_management_requires_admin_and_supports_crud() {
    let server = TestServer::start(seeded_state(20));
    assert_eq!(
        register(server.addr, "Biasa", "biasa@example.com").status,
        201
    );
    let user_login = login(server.addr, "biasa@example.com", PASSWORD);
    assert_eq!(user_login.status, 200);
    let user_token = user_login.json()["accessToken"]
        .as_str()
        .expect("token user")
        .to_owned();

    // Endpoint administratif terlindungi.
    assert_eq!(
        request(server.addr, "GET", "/api/v1/users", None, None).status,
        401
    );
    assert_eq!(
        request(server.addr, "GET", "/api/v1/users", Some(&user_token), None).status,
        403
    );
    assert_eq!(
        request(
            server.addr,
            "POST",
            "/api/v1/users",
            Some(&user_token),
            Some(&json!({ "name": "X", "email": "x@example.com", "password": PASSWORD })),
        )
        .status,
        403
    );

    let admin = admin_token(server.addr);

    let list = request(
        server.addr,
        "GET",
        "/api/v1/users?page=1&limit=1",
        Some(&admin),
        None,
    );
    assert_eq!(list.status, 200, "body: {}", list.body);
    let page = list.json();
    assert_eq!(page["page"], 1);
    assert_eq!(page["limit"], 1);
    assert_eq!(page["items"].as_array().expect("items").len(), 1);
    assert_eq!(page["total"], 2);
    assert_no_secret_leak(&list);

    let search = request(
        server.addr,
        "GET",
        "/api/v1/users?search=biasa",
        Some(&admin),
        None,
    );
    assert_eq!(search.status, 200);
    assert_eq!(search.json()["total"], 1);
    assert_eq!(search.json()["items"][0]["email"], "biasa@example.com");

    let created = request(
        server.addr,
        "POST",
        "/api/v1/users",
        Some(&admin),
        Some(&json!({
            "fullName": "Staf Baru",
            "email": "staf@example.com",
            "password": PASSWORD,
            "platformRole": "user",
        })),
    );
    assert_eq!(created.status, 201, "body: {}", created.body);
    let created_body = created.json();
    let created_id = created_body["user"]["id"]
        .as_str()
        .expect("id user")
        .to_owned();
    assert_eq!(created_body["user"]["platformRole"], "user");
    assert_no_secret_leak(&created);

    // `owner`/`staff` bukan platform role dan harus ditolak saat deserialisasi.
    for legacy_role in ["owner", "staff"] {
        let rejected = request(
            server.addr,
            "POST",
            "/api/v1/users",
            Some(&admin),
            Some(&json!({
                "fullName": "Legacy",
                "email": format!("{legacy_role}@example.com"),
                "password": PASSWORD,
                "platformRole": legacy_role,
            })),
        );
        assert_eq!(rejected.status, 400, "body: {}", rejected.body);
        assert_eq!(rejected.json()["error"]["code"], "VALIDATION_ERROR");
    }

    let detail = request(
        server.addr,
        "GET",
        &format!("/api/v1/users/{created_id}"),
        Some(&admin),
        None,
    );
    assert_eq!(detail.status, 200, "body: {}", detail.body);
    assert_eq!(detail.json()["user"]["fullName"], "Staf Baru");

    assert_eq!(
        request(
            server.addr,
            "GET",
            "/api/v1/users/00000000-0000-4000-8000-000000000099",
            Some(&admin),
            None,
        )
        .status,
        404
    );
    assert_eq!(
        request(
            server.addr,
            "GET",
            "/api/v1/users/bukan-uuid",
            Some(&admin),
            None
        )
        .status,
        400
    );

    // Update: nama/email/role, tolak field password_hash dan email duplikat.
    let forbidden_field = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/users/{created_id}"),
        Some(&admin),
        Some(&json!({ "passwordHash": "x" })),
    );
    assert_eq!(forbidden_field.status, 400);

    let duplicate_email = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/users/{created_id}"),
        Some(&admin),
        Some(&json!({ "email": "biasa@example.com" })),
    );
    assert_eq!(duplicate_email.status, 409);

    let updated = request(
        server.addr,
        "PATCH",
        &format!("/api/v1/users/{created_id}"),
        Some(&admin),
        Some(&json!({ "fullName": "Staf Diperbarui", "email": "staf2@example.com" })),
    );
    assert_eq!(updated.status, 200, "body: {}", updated.body);
    assert_eq!(updated.json()["user"]["fullName"], "Staf Diperbarui");
    assert_eq!(updated.json()["user"]["email"], "staf2@example.com");
    assert_no_secret_leak(&updated);

    // Soft delete: akun tidak bisa login lagi.
    let deleted = request(
        server.addr,
        "DELETE",
        &format!("/api/v1/users/{created_id}"),
        Some(&admin),
        None,
    );
    assert_eq!(deleted.status, 204);
    let login_deactivated = login(server.addr, "staf2@example.com", PASSWORD);
    assert_eq!(login_deactivated.status, 401);
    assert_eq!(
        request(
            server.addr,
            "DELETE",
            "/api/v1/users/00000000-0000-4000-8000-000000000099",
            Some(&admin),
            None,
        )
        .status,
        404
    );
}

#[test]
fn rejects_malformed_auth_header_and_legacy_token_without_platform_role() {
    let server = TestServer::start(seeded_state(10));

    for header in ["Basic abc", "Bearer", "Bearer    "] {
        let reply = request_with_auth_header(server.addr, "/api/v1/auth/me", header);
        assert_eq!(reply.status, 401, "header={header} body={}", reply.body);
        assert_eq!(reply.json()["error"]["code"], "UNAUTHENTICATED");
    }

    // Token legacy yang valid tetapi tidak memuat role platform tidak boleh
    // dianggap terautentikasi pada endpoint Axum (fail-closed).
    let jwt = JwtService::new(TEST_SECRET.to_vec(), 3600).expect("JWT test");
    let legacy = jwt.issue(ADMIN_ID, "store-legacy").expect("legacy token");
    let reply = request(
        server.addr,
        "GET",
        "/api/v1/users",
        Some(&legacy.token),
        None,
    );
    assert_eq!(reply.status, 401, "body: {}", reply.body);
    assert_eq!(reply.json()["error"]["code"], "UNAUTHENTICATED");
}

#[test]
fn register_and_login_are_rate_limited() {
    let server = TestServer::start(seeded_state(2));
    assert_eq!(
        register(server.addr, "Satu", "satu@example.com").status,
        201
    );
    assert_eq!(register(server.addr, "Dua", "dua@example.com").status, 201);

    let limited = register(server.addr, "Tiga", "tiga@example.com");
    assert_eq!(limited.status, 429, "body: {}", limited.body);
    assert_eq!(limited.json()["error"]["code"], "RATE_LIMITED");
    assert!(
        limited
            .headers
            .get("retry-after")
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|secs| secs >= 1),
        "Retry-After harus ada: {:?}",
        limited.headers
    );

    // Bucket login terpisah dari register.
    assert_eq!(login(server.addr, ADMIN_EMAIL, ADMIN_PASSWORD).status, 200);
    assert_eq!(login(server.addr, ADMIN_EMAIL, ADMIN_PASSWORD).status, 200);
    let login_limited = login(server.addr, ADMIN_EMAIL, ADMIN_PASSWORD);
    assert_eq!(login_limited.status, 429, "body: {}", login_limited.body);
}
