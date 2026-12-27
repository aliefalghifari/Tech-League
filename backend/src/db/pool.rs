//! Pool koneksi PostgreSQL std-only dengan batas total koneksi dan timeout acquire.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use postgres::Client;

use crate::db::{DbError, connect_with_tls};

#[derive(Debug, Clone)]
pub struct PoolConfig {
    pub max_size: usize,
    pub acquire_timeout: Duration,
    pub ssl_root_cert: Option<PathBuf>,
}

struct PoolState {
    idle: Vec<Client>,
    total: usize,
}

struct PgPoolInner {
    database_url: String,
    config: PoolConfig,
    state: Mutex<PoolState>,
    available: Condvar,
}

/// Pool koneksi sinkron; lock hanya dipegang saat memilih/mengembalikan koneksi,
/// tidak saat connect atau query.
#[derive(Clone)]
pub struct PgPool {
    inner: Arc<PgPoolInner>,
}

impl Drop for PgPoolInner {
    fn drop(&mut self) {
        let clients = match self.state.get_mut() {
            Ok(state) => std::mem::take(&mut state.idle),
            Err(poisoned) => std::mem::take(&mut poisoned.into_inner().idle),
        };
        if !clients.is_empty() {
            // `postgres::Client::drop` menjalankan runtime internalnya; drop di
            // thread std terpisah agar aman saat pool dilepas dari runtime Tokio.
            let _ = std::thread::spawn(move || drop(clients)).join();
        }
    }
}

impl PgPool {
    pub fn new(database_url: impl Into<String>, config: PoolConfig) -> Self {
        let max_size = config.max_size.max(1);
        Self {
            inner: Arc::new(PgPoolInner {
                database_url: database_url.into(),
                config: PoolConfig { max_size, ..config },
                state: Mutex::new(PoolState {
                    idle: Vec::new(),
                    total: 0,
                }),
                available: Condvar::new(),
            }),
        }
    }

    pub fn acquire(&self) -> Result<PooledClient, DbError> {
        let deadline = Instant::now() + self.inner.config.acquire_timeout;
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| DbError::Config("lock pool rusak".to_owned()))?;

        loop {
            while let Some(client) = state.idle.pop() {
                if client.is_closed() {
                    state.total = state.total.saturating_sub(1);
                    continue;
                }
                return Ok(PooledClient::new(client, Arc::clone(&self.inner)));
            }

            if state.total < self.inner.config.max_size {
                state.total += 1;
                drop(state);
                match connect_with_tls(
                    &self.inner.database_url,
                    self.inner.config.ssl_root_cert.as_deref(),
                ) {
                    Ok(client) => {
                        return Ok(PooledClient::new(client, Arc::clone(&self.inner)));
                    }
                    Err(err) => {
                        if let Ok(mut guard) = self.inner.state.lock() {
                            guard.total = guard.total.saturating_sub(1);
                        }
                        self.inner.available.notify_one();
                        return Err(err);
                    }
                }
            }

            let now = Instant::now();
            if now >= deadline {
                return Err(DbError::PoolTimeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, wait) = self
                .inner
                .available
                .wait_timeout(state, remaining)
                .map_err(|_| DbError::Config("lock pool rusak".to_owned()))?;
            state = guard;
            if wait.timed_out()
                && state.idle.is_empty()
                && state.total >= self.inner.config.max_size
            {
                return Err(DbError::PoolTimeout);
            }
        }
    }

    pub fn size(&self) -> usize {
        self.inner.config.max_size
    }
}

/// Koneksi pinjaman pool. Koneksi dikembalikan atau ditutup saat guard di-drop.
pub struct PooledClient {
    client: Option<Client>,
    inner: Arc<PgPoolInner>,
}

impl PooledClient {
    fn new(client: Client, inner: Arc<PgPoolInner>) -> Self {
        Self {
            client: Some(client),
            inner,
        }
    }

    pub fn client(&self) -> Result<&Client, DbError> {
        self.client.as_ref().ok_or(DbError::PoolClosed)
    }

    pub fn client_mut(&mut self) -> Result<&mut Client, DbError> {
        self.client.as_mut().ok_or(DbError::PoolClosed)
    }
}

impl Drop for PooledClient {
    fn drop(&mut self) {
        let Some(client) = self.client.take() else {
            return;
        };
        let closed = client.is_closed();
        if let Ok(mut state) = self.inner.state.lock() {
            if closed {
                state.total = state.total.saturating_sub(1);
            } else {
                state.idle.push(client);
            }
        }
        self.inner.available.notify_one();
    }
}
