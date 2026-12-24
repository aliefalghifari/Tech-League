//! Lapisan HTTP API v1: server `std::net`, routing, CORS, dan dispatch handler.

pub mod error;
pub mod handlers;
pub mod http;
pub mod router;
pub mod routes;
mod validate;

use std::collections::VecDeque;
use std::io::BufReader;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::api::error::ApiError;
use crate::api::handlers::{auth, catalog, dashboard, inventory, orders, products, qc};
use crate::api::http::{Request, Response};
use crate::auth::{AuthError, JwtService, RateLimiter};
use crate::config::Config;
use crate::db::sqlx_pool::SqlxPool;
use crate::db::{DbError, PgPool, PoolConfig, PooledClient};
use crate::logging;
use crate::stores::{
    InMemoryStoreAccessRepository, PostgresStoreAccessRepository, StoreAccessRepository,
};
use crate::users::{InMemoryUserRepository, PostgresUserRepository, UserRepository};

const DEFAULT_POOL_ACQUIRE_TIMEOUT: Duration = Duration::from_millis(5_000);

/// State bersama per server: pool DB, layanan JWT, CORS, rate limit, dan batas HTTP.
#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
    /// Pool SQLx untuk autentikasi/pengguna (AXUM-06); `None` hanya pada
    /// konstruktor test/legacy `AppState::new`.
    sqlx_pool: Option<Arc<SqlxPool>>,
    jwt: JwtService,
    allowed_origins: Arc<Vec<String>>,
    rate_limiter: Arc<RateLimiter>,
    users: Arc<dyn UserRepository>,
    store_access: Arc<dyn StoreAccessRepository>,
    refresh_token_ttl_secs: i64,
    cookie_secure: bool,
    http_max_connections: usize,
    http_queue_size: usize,
}

impl AppState {
    /// Konstruksi state dengan konfigurasi default (untuk test/lokal).
    pub fn new(database_url: impl Into<String>, jwt: JwtService) -> Self {
        Self {
            pool: PgPool::new(
                database_url,
                PoolConfig {
                    max_size: crate::config::DEFAULT_DATABASE_POOL_SIZE,
                    acquire_timeout: DEFAULT_POOL_ACQUIRE_TIMEOUT,
                    ssl_root_cert: None,
                },
            ),
            sqlx_pool: None,
            jwt,
            allowed_origins: Arc::new(
                crate::config::DEFAULT_ALLOWED_ORIGINS
                    .iter()
                    .map(|origin| (*origin).to_owned())
                    .collect(),
            ),
            rate_limiter: Arc::new(RateLimiter::new(
                crate::config::DEFAULT_AUTH_RATE_LIMIT_MAX,
                Duration::from_secs(crate::config::DEFAULT_AUTH_RATE_LIMIT_WINDOW_SECS),
            )),
            users: Arc::new(InMemoryUserRepository::new()),
            store_access: Arc::new(InMemoryStoreAccessRepository::new()),
            refresh_token_ttl_secs: (crate::config::DEFAULT_REFRESH_TOKEN_TTL_DAYS * 24 * 60 * 60)
                as i64,
            cookie_secure: false,
            http_max_connections: crate::config::DEFAULT_HTTP_MAX_CONNECTIONS,
            http_queue_size: crate::config::DEFAULT_HTTP_QUEUE_SIZE,
        }
    }

    /// Bangun state produksi dari `Config` tervalidasi dan pool SQLx yang sudah
    /// terhubung saat startup. Pengguna selalu tersimpan di PostgreSQL.
    pub fn from_config(config: &Config, sqlx_pool: Arc<SqlxPool>) -> Result<Self, AuthError> {
        let jwt = JwtService::new(config.jwt_secret.clone(), config.jwt_ttl_secs)?;
        let users = Arc::new(PostgresUserRepository::new(Arc::clone(&sqlx_pool)));
        let store_access = Arc::new(PostgresStoreAccessRepository::new(Arc::clone(&sqlx_pool)));
        Ok(Self {
            pool: PgPool::new(
                config.database_url.clone(),
                PoolConfig {
                    max_size: config.database_pool_size,
                    acquire_timeout: config.database_acquire_timeout,
                    ssl_root_cert: config.database_ssl_root_cert.clone(),
                },
            ),
            sqlx_pool: Some(sqlx_pool),
            jwt,
            allowed_origins: Arc::new(config.allowed_origins.clone()),
            rate_limiter: Arc::new(RateLimiter::new(
                config.auth_rate_limit_max,
                Duration::from_secs(config.auth_rate_limit_window_secs),
            )),
            users,
            store_access,
            refresh_token_ttl_secs: i64::try_from(config.refresh_token_ttl_secs)
                .unwrap_or(i64::MAX),
            cookie_secure: config.cookie_secure,
            http_max_connections: config.http_max_connections,
            http_queue_size: config.http_queue_size,
        })
    }

    pub fn with_allowed_origins(mut self, origins: Vec<String>) -> Self {
        self.allowed_origins = Arc::new(origins);
        self
    }

    pub fn with_jwt(mut self, jwt: JwtService) -> Self {
        self.jwt = jwt;
        self
    }

    pub fn with_rate_limit(mut self, max_attempts: usize, window: Duration) -> Self {
        self.rate_limiter = Arc::new(RateLimiter::new(max_attempts, window));
        self
    }

    pub fn with_http_limits(mut self, max_connections: usize, queue_size: usize) -> Self {
        self.http_max_connections = max_connections.max(1);
        self.http_queue_size = queue_size.max(1);
        self
    }

    pub fn jwt(&self) -> &JwtService {
        &self.jwt
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Pool SQLx bersama untuk repository/auth (AXUM-06).
    pub fn sqlx_pool(&self) -> Option<&SqlxPool> {
        self.sqlx_pool.as_deref()
    }

    pub fn refresh_token_ttl_secs(&self) -> i64 {
        self.refresh_token_ttl_secs
    }

    pub fn cookie_secure(&self) -> bool {
        self.cookie_secure
    }

    /// Repository pengguna (PostgreSQL pada produksi, in-memory pada test legacy).
    pub fn users(&self) -> &dyn UserRepository {
        self.users.as_ref()
    }

    pub fn with_user_repository(mut self, users: Arc<dyn UserRepository>) -> Self {
        self.users = users;
        self
    }

    /// Repository akses toko atomik (`store_members` + `stores`).
    pub fn store_access(&self) -> &dyn StoreAccessRepository {
        self.store_access.as_ref()
    }

    /// Ambil koneksi dari pool; kegagalan dipetakan ke envelope API tanpa detail internal.
    pub fn acquire(&self) -> Result<PooledClient, ApiError> {
        self.pool.acquire().map_err(|err| match err {
            DbError::PoolTimeout => {
                ApiError::service_unavailable("Server sedang sibuk. Coba lagi beberapa saat lagi.")
            }
            other => ApiError::internal(format!("database: {other}")),
        })
    }

    /// Batasi percobaan endpoint autentikasi per IP klien.
    pub fn check_auth_rate_limit(
        &self,
        operation: &str,
        request: &Request,
    ) -> Result<(), ApiError> {
        let client = request.client_ip.as_deref().unwrap_or("unknown");
        self.check_rate_limit(operation, client)
    }

    /// Versi netral transport untuk handler Axum (IP dari `ConnectInfo`).
    pub fn check_rate_limit(&self, operation: &str, client: &str) -> Result<(), ApiError> {
        let key = format!("{operation}:{client}");
        match self.rate_limiter.check(&key) {
            Ok(()) => Ok(()),
            Err(retry_after) => {
                let secs = retry_after
                    .as_secs()
                    .saturating_add(u64::from(retry_after.subsec_nanos() > 0))
                    .max(1);
                Err(ApiError::rate_limited(secs))
            }
        }
    }

    pub(crate) fn is_allowed_origin(&self, origin: &str) -> bool {
        self.allowed_origins.iter().any(|allowed| allowed == origin)
    }
}

struct ConnectionQueue {
    items: Mutex<VecDeque<TcpStream>>,
    available: Condvar,
}

impl ConnectionQueue {
    fn new() -> Self {
        Self {
            items: Mutex::new(VecDeque::new()),
            available: Condvar::new(),
        }
    }

    fn push(&self, stream: TcpStream, capacity: usize) -> bool {
        let mut items = match self.items.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if items.len() >= capacity {
            return false;
        }
        items.push_back(stream);
        self.available.notify_one();
        true
    }

    fn pop(&self) -> TcpStream {
        let mut items = match self.items.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if let Some(stream) = items.pop_front() {
                return stream;
            }
            items = match self.available.wait(items) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }
}

/// Server HTTP sinkron dengan worker terbatas dan antrean koneksi terbatas.
pub struct Server {
    listener: TcpListener,
    state: AppState,
}

impl Server {
    pub fn bind(addr: SocketAddr, state: AppState) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        Ok(Self { listener, state })
    }

    pub fn with_state(listener: TcpListener, state: AppState) -> Self {
        Self { listener, state }
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Jalankan loop accept tanpa henti.
    pub fn serve(self) -> std::io::Result<()> {
        let addr = self.listener.local_addr()?;
        logging::info(
            "http",
            &format!(
                "{} HTTP server mendengarkan di http://{} ({} worker, antrean {})",
                env!("CARGO_PKG_NAME"),
                addr,
                self.state.http_max_connections,
                self.state.http_queue_size
            ),
        );

        let queue = Arc::new(ConnectionQueue::new());
        for _ in 0..self.state.http_max_connections.max(1) {
            let queue = Arc::clone(&queue);
            let state = self.state.clone();
            thread::spawn(move || {
                loop {
                    let stream = queue.pop();
                    if let Err(err) = handle_connection(stream, &state) {
                        logging::warn("http", &format!("koneksi gagal: {err}"));
                    }
                }
            });
        }

        spawn_session_cleanup(self.state.clone());

        let queue_capacity = self.state.http_queue_size.max(1);
        for incoming in self.listener.incoming() {
            match incoming {
                Ok(mut stream) => {
                    let queued = match stream.try_clone() {
                        Ok(clone) => clone,
                        Err(err) => {
                            logging::warn("http", &format!("gagal menyiapkan koneksi: {err}"));
                            continue;
                        }
                    };
                    if !queue.push(queued, queue_capacity) {
                        logging::warn("http", "antrean koneksi penuh; menolak koneksi baru");
                        let _ = http::configure_stream(&stream);
                        let response = ApiError::service_unavailable(
                            "Server sedang sibuk. Coba lagi beberapa saat lagi.",
                        )
                        .to_response();
                        let _ = http::write_response(&mut stream, &response, None);
                    }
                }
                Err(err) => logging::warn("http", &format!("accept gagal: {err}")),
            }
        }
        Ok(())
    }

    /// Jalankan server di thread latar (untuk test).
    pub fn spawn(self) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            if let Err(err) = self.serve() {
                logging::error("http", &format!("server berhenti: {err}"));
            }
        })
    }
}

fn spawn_session_cleanup(state: AppState) {
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(3600));
            match state.pool.acquire() {
                Ok(mut pooled) => match pooled.client_mut() {
                    Ok(client) => match crate::auth::cleanup_sessions(client) {
                        Ok(removed) if removed > 0 => {
                            logging::info(
                                "auth",
                                &format!("{removed} sesi kedaluwarsa dibersihkan"),
                            );
                        }
                        Ok(_) => {}
                        Err(err) => logging::warn("auth", &format!("cleanup sesi gagal: {err}")),
                    },
                    Err(err) => logging::warn("auth", &format!("cleanup sesi gagal: {err}")),
                },
                Err(err) => logging::warn("auth", &format!("cleanup sesi gagal: {err}")),
            }
        }
    });
}

fn handle_connection(mut stream: TcpStream, state: &AppState) -> std::io::Result<()> {
    http::configure_stream(&stream)?;
    let client_ip = stream.peer_addr().ok().map(|addr| addr.ip().to_string());
    let read_stream = stream.try_clone()?;
    let mut reader = BufReader::new(read_stream);

    let head = match http::read_head(&mut reader) {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(()),
        Err(err) => {
            let response = err.to_response();
            return http::write_response(&mut stream, &response, None);
        }
    };

    let origin = head.headers.get("origin").cloned();
    let allowed_origin = origin
        .as_deref()
        .filter(|value| state.is_allowed_origin(value));

    if head.method == "OPTIONS" {
        let mut response = Response::empty(204)
            .with_header("Access-Control-Allow-Methods", "GET, POST, PATCH, OPTIONS")
            .with_header(
                "Access-Control-Allow-Headers",
                "Authorization, Content-Type",
            );
        if allowed_origin.is_some() {
            response = response.with_header("Access-Control-Max-Age", "600");
        }
        return http::write_response(&mut stream, &response, allowed_origin);
    }

    let response = match http::read_body(&mut reader, head, client_ip) {
        Ok(request) => match dispatch(state, &request) {
            Ok(response) => response,
            Err(err) => err.to_response(),
        },
        Err(err) => err.to_response(),
    };
    http::write_response(&mut stream, &response, allowed_origin)
}

fn dispatch(state: &AppState, request: &Request) -> Result<Response, ApiError> {
    let not_found = || ApiError::not_found("Endpoint tidak ditemukan.");
    let Some(rest) = request.path.strip_prefix("/api/v1") else {
        return Err(not_found());
    };
    if !rest.is_empty() && !rest.starts_with('/') {
        return Err(not_found());
    }
    let segments: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        rest.trim_start_matches('/').split('/').collect()
    };

    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["health"]) => Ok(catalog::health(state)),
        ("GET", ["store-categories"]) => {
            let mut pooled = state.acquire()?;
            let client = pooled
                .client_mut()
                .map_err(|err| ApiError::internal(format!("pool: {err}")))?;
            catalog::store_categories(client)
        }
        ("POST", ["auth", "register"]) => auth::register(state, request),
        ("POST", ["auth", "login"]) => auth::login(state, request),
        ("POST", ["auth", "logout"]) => {
            let (mut pooled, auth) = handlers::require_auth(state, request)?;
            let client = pooled
                .client_mut()
                .map_err(|err| ApiError::internal(format!("pool: {err}")))?;
            auth::logout(client, &auth)
        }
        ("GET", ["auth", "me"]) => {
            let (_pooled, auth) = handlers::require_auth(state, request)?;
            Ok(auth::me(&auth))
        }
        ("GET", ["dashboard"]) => {
            let (mut pooled, auth) = handlers::require_auth(state, request)?;
            let client = pooled
                .client_mut()
                .map_err(|err| ApiError::internal(format!("pool: {err}")))?;
            dashboard::dashboard(client, &auth)
        }
        ("GET", ["products"]) => with_auth_client(state, request, |client, auth| {
            products::list(client, auth, request)
        }),
        ("POST", ["products"]) => with_auth_client(state, request, |client, auth| {
            products::create(client, auth, request)
        }),
        ("GET", ["products", id]) => with_auth_client(state, request, |client, auth| {
            products::detail(client, auth, id)
        }),
        ("PATCH", ["products", id]) => with_auth_client(state, request, |client, auth| {
            products::update(client, auth, id, request)
        }),
        ("GET", ["inventory"]) => with_auth_client(state, request, |client, auth| {
            inventory::list_inventory(client, auth, request)
        }),
        ("POST", ["inventory", product_id, "movements"]) => {
            with_auth_client(state, request, |client, auth| {
                inventory::create_movement(client, auth, product_id, request)
            })
        }
        ("GET", ["inventory", product_id, "movements"]) => {
            with_auth_client(state, request, |client, auth| {
                inventory::list_movements(client, auth, product_id, request)
            })
        }
        ("GET", ["orders"]) => with_auth_client(state, request, |client, auth| {
            orders::list(client, auth, request)
        }),
        ("POST", ["orders"]) => with_auth_client(state, request, |client, auth| {
            orders::create(client, auth, request)
        }),
        ("GET", ["orders", id]) => with_auth_client(state, request, |client, auth| {
            orders::detail(client, auth, id)
        }),
        ("PATCH", ["orders", id]) => with_auth_client(state, request, |client, auth| {
            orders::update(client, auth, id, request)
        }),
        ("GET", ["qc-sops"]) => with_auth_client(state, request, |client, auth| {
            qc::list_sops(client, auth, request)
        }),
        ("POST", ["qc-sops"]) => with_auth_client(state, request, |client, auth| {
            qc::create_sop(client, auth, request)
        }),
        ("GET", ["qc-sops", id]) => with_auth_client(state, request, |client, auth| {
            qc::sop_detail(client, auth, id)
        }),
        ("PATCH", ["qc-sops", id]) => with_auth_client(state, request, |client, auth| {
            qc::update_sop(client, auth, id, request)
        }),
        ("GET", ["qc-inspections"]) => with_auth_client(state, request, |client, auth| {
            qc::list_inspections(client, auth, request)
        }),
        ("POST", ["qc-inspections"]) => with_auth_client(state, request, |client, auth| {
            qc::create_inspection(client, auth, request)
        }),
        ("GET", ["qc-inspections", id]) => with_auth_client(state, request, |client, auth| {
            qc::inspection_detail(client, auth, id)
        }),
        ("PATCH", ["qc-inspections", id]) => with_auth_client(state, request, |client, auth| {
            qc::update_inspection(client, auth, id, request)
        }),
        ("POST", ["qc-inspections", id, "reinspect"]) => {
            with_auth_client(state, request, |client, auth| {
                qc::reinspect(client, auth, id)
            })
        }
        _ => {
            if let Some(allow) = allowed_methods(segments.as_slice()) {
                Err(ApiError::method_not_allowed(allow))
            } else {
                Err(not_found())
            }
        }
    }
}

fn with_auth_client<F>(
    state: &AppState,
    request: &Request,
    handler: F,
) -> Result<Response, ApiError>
where
    F: FnOnce(&mut postgres::Client, &crate::auth::AuthContext) -> Result<Response, ApiError>,
{
    let (mut pooled, auth) = handlers::require_auth(state, request)?;
    let client = pooled
        .client_mut()
        .map_err(|err| ApiError::internal(format!("pool: {err}")))?;
    handler(client, &auth)
}

fn allowed_methods(segments: &[&str]) -> Option<&'static str> {
    match segments {
        ["health"] | ["store-categories"] | ["auth", "me"] | ["dashboard"] | ["inventory"] => {
            Some("GET")
        }
        ["auth", "register"] | ["auth", "login"] | ["auth", "logout"] => Some("POST"),
        ["products"] | ["orders"] | ["qc-sops"] | ["qc-inspections"] => Some("GET, POST"),
        ["products", _] | ["orders", _] | ["qc-sops", _] | ["qc-inspections", _] => {
            Some("GET, PATCH")
        }
        ["inventory", _, "movements"] => Some("GET, POST"),
        ["qc-inspections", _, "reinspect"] => Some("POST"),
        _ => None,
    }
}
