mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use serde_json::Value;
use tech_league_backend::api::{AppState, Server};
use tech_league_backend::auth::JwtService;

const UNREACHABLE_DB: &str = "postgres://postgres@127.0.0.1:1/toko";

fn test_state(database_url: &str) -> AppState {
    let jwt = JwtService::ephemeral(3600).expect("JWT test");
    AppState::new(database_url, jwt)
}

fn start_server_with(database_url: &str, state: AppState) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind port test");
    let addr = listener.local_addr().expect("alamat listener");
    let server = Server::with_state(listener, state);
    server.spawn();
    addr
}

fn start_server(database_url: &str) -> SocketAddr {
    start_server_with(database_url, test_state(database_url))
}

struct HttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResponse {
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    for (name, value) in headers {
        raw.push_str(&format!("{name}: {value}\r\n"));
    }
    if body.is_some() {
        raw.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    raw.push_str("\r\n");

    let mut stream = TcpStream::connect(addr).expect("koneksi ke server test");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set timeout");
    stream.write_all(raw.as_bytes()).expect("kirim header");
    if body.is_some() {
        stream.write_all(body_bytes).expect("kirim body");
    }
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("baca response");
    let text = String::from_utf8(response).expect("response UTF-8");
    let (head, body) = text.split_once("\r\n\r\n").expect("response terpisah");
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split(' ')
        .nth(1)
        .expect("kode status")
        .parse()
        .expect("status numerik");
    let mut response_headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            response_headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    HttpResponse {
        status,
        headers: response_headers,
        body: body.to_owned(),
    }
}

#[test]
fn health_returns_degraded_when_database_unavailable() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(addr, "GET", "/api/v1/health", &[], None);
    assert_eq!(response.status, 503);
    let json: Value = serde_json::from_str(&response.body).expect("JSON health");
    assert_eq!(json, serde_json::json!({ "status": "degraded" }));
}

#[test]
fn unknown_route_returns_404_envelope() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(addr, "GET", "/api/v1/tidak-ada", &[], None);
    assert_eq!(response.status, 404);
    let json: Value = serde_json::from_str(&response.body).expect("JSON error");
    assert_eq!(json["error"]["code"], "NOT_FOUND");
    assert!(
        json["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty())
    );
    assert_eq!(
        response.headers.get("content-type").map(String::as_str),
        Some("application/json; charset=utf-8")
    );
}

#[test]
fn auth_me_without_token_returns_401_before_database() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(addr, "GET", "/api/v1/auth/me", &[], None);
    assert_eq!(response.status, 401);
    let json: Value = serde_json::from_str(&response.body).expect("JSON error");
    assert_eq!(json["error"]["code"], "UNAUTHENTICATED");
}

#[test]
fn malformed_json_body_returns_validation_error() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(
        addr,
        "POST",
        "/api/v1/auth/login",
        &[("Content-Type", "application/json")],
        Some("{"),
    );
    assert_eq!(response.status, 400);
    let json: Value = serde_json::from_str(&response.body).expect("JSON error");
    assert_eq!(json["error"]["code"], "VALIDATION_ERROR");
}

#[test]
fn non_json_content_type_returns_415() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(
        addr,
        "POST",
        "/api/v1/auth/login",
        &[("Content-Type", "text/plain")],
        Some("{}"),
    );
    assert_eq!(response.status, 415);
    let json: Value = serde_json::from_str(&response.body).expect("JSON error");
    assert_eq!(json["error"]["code"], "UNSUPPORTED_MEDIA_TYPE");
}

#[test]
fn oversized_body_returns_413() {
    let addr = start_server(UNREACHABLE_DB);
    let raw = "POST /api/v1/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n";
    let mut stream = TcpStream::connect(addr).expect("koneksi ke server test");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set timeout");
    stream.write_all(raw.as_bytes()).expect("kirim header");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("baca response");
    assert!(
        response.starts_with("HTTP/1.1 413 "),
        "response: {response}"
    );
    assert!(response.contains("PAYLOAD_TOO_LARGE"));
}

#[test]
fn cors_preflight_allows_configured_origin_without_wildcard() {
    let addr = start_server(UNREACHABLE_DB);
    let response = request(
        addr,
        "OPTIONS",
        "/api/v1/products",
        &[
            ("Origin", "http://localhost:5173"),
            ("Access-Control-Request-Method", "POST"),
        ],
        None,
    );
    assert_eq!(response.status, 204);
    assert_eq!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("http://localhost:5173")
    );
    assert_ne!(
        response
            .headers
            .get("access-control-allow-origin")
            .map(String::as_str),
        Some("*")
    );
    assert!(
        response
            .headers
            .get("access-control-allow-headers")
            .is_some_and(|value| value.contains("Authorization") && value.contains("Content-Type"))
    );

    let disallowed = request(
        addr,
        "OPTIONS",
        "/api/v1/products",
        &[
            ("Origin", "http://evil.example"),
            ("Access-Control-Request-Method", "POST"),
        ],
        None,
    );
    assert_eq!(disallowed.status, 204);
    assert!(
        !disallowed
            .headers
            .contains_key("access-control-allow-origin")
    );
}

#[test]
fn health_returns_ok_with_migrated_database() {
    let Some(database_url) = common::optional_test_database_url("http_api") else {
        return;
    };
    let addr = start_server(&database_url);
    let response = request(addr, "GET", "/api/v1/health", &[], None);
    assert_eq!(response.status, 200, "body: {}", response.body);
    let json: Value = serde_json::from_str(&response.body).expect("JSON health");
    assert_eq!(json, serde_json::json!({ "status": "ok" }));
}
