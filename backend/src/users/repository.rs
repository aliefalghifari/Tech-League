//! Repository pengguna: kontrak + implementasi in-memory (AXUM-03).
//!
//! Implementasi PostgreSQL menyusul AXUM-05; trait ini adalah seam-nya.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard};

use super::model::{NewUser, UpdateUser, User, UserListQuery, UserPage, timestamp_now};

/// Future boxed agar `UserRepository` bisa dipakai sebagai trait object
/// (`Arc<dyn UserRepository>`) di `AppState`.
pub type RepositoryFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, RepositoryError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryError {
    /// Email sudah dipakai akun lain (termasuk beda kapitalisasi).
    DuplicateEmail,
    /// Nama timezone bukan zona IANA yang dikenali PostgreSQL.
    InvalidTimezone,
    Backend(String),
}

impl fmt::Display for RepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateEmail => f.write_str("email sudah terdaftar"),
            Self::InvalidTimezone => f.write_str("zona waktu tidak valid"),
            Self::Backend(detail) => write!(f, "kesalahan repository pengguna: {detail}"),
        }
    }
}

impl std::error::Error for RepositoryError {}

/// Kontrak repository pengguna. Method mengembalikan future boxed `Send` agar
/// aman dipakai di handler Axum dan sebagai trait object.
pub trait UserRepository: Send + Sync {
    fn find_by_email(&self, email: &str) -> RepositoryFuture<'_, Option<User>>;

    fn find_by_id(&self, id: &str) -> RepositoryFuture<'_, Option<User>>;

    fn create(&self, user: NewUser) -> RepositoryFuture<'_, User>;

    fn list(&self, query: UserListQuery) -> RepositoryFuture<'_, UserPage>;

    fn update(&self, id: &str, update: UpdateUser) -> RepositoryFuture<'_, Option<User>>;

    fn deactivate(&self, id: &str) -> RepositoryFuture<'_, bool>;
}

/// Repository sementara berbasis memori; data hilang saat proses berhenti.
#[derive(Default)]
pub struct InMemoryUserRepository {
    users: Mutex<HashMap<String, User>>,
}

impl InMemoryUserRepository {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sisipkan user apa adanya (fixture/test atau seed admin lokal).
    pub fn insert(&self, user: User) {
        self.lock().insert(user.id.clone(), user);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, User>> {
        match self.users.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl UserRepository for InMemoryUserRepository {
    fn find_by_email(&self, email: &str) -> RepositoryFuture<'_, Option<User>> {
        let email = email.to_owned();
        Box::pin(async move {
            let users = self.lock();
            Ok(users.values().find(|user| user.email == email).cloned())
        })
    }

    fn find_by_id(&self, id: &str) -> RepositoryFuture<'_, Option<User>> {
        let id = id.to_owned();
        Box::pin(async move {
            let users = self.lock();
            Ok(users.get(&id).cloned())
        })
    }

    fn create(&self, user: NewUser) -> RepositoryFuture<'_, User> {
        Box::pin(async move {
            let id = generate_uuid_v4()?;
            let mut users = self.lock();
            if users.values().any(|existing| existing.email == user.email) {
                return Err(RepositoryError::DuplicateEmail);
            }
            let now = timestamp_now();
            let user = User {
                id,
                full_name: user.full_name,
                email: user.email,
                password_hash: user.password_hash,
                platform_role: user.platform_role,
                is_active: true,
                timezone: user.timezone,
                created_at: now.clone(),
                updated_at: now,
            };
            users.insert(user.id.clone(), user.clone());
            Ok(user)
        })
    }

    fn list(&self, query: UserListQuery) -> RepositoryFuture<'_, UserPage> {
        Box::pin(async move {
            let users = self.lock();
            let needle = query
                .search
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_lowercase);
            let mut items: Vec<User> = users
                .values()
                .filter(|user| match &needle {
                    Some(needle) => {
                        user.full_name.to_lowercase().contains(needle)
                            || user.email.contains(needle.as_str())
                    }
                    None => true,
                })
                .cloned()
                .collect();
            items.sort_by(|a, b| a.id.cmp(&b.id));
            let total = items.len();
            let offset = u64::from(query.page.saturating_sub(1)) * u64::from(query.limit);
            let items = items
                .into_iter()
                .skip(offset as usize)
                .take(query.limit as usize)
                .collect();
            Ok(UserPage {
                items,
                total,
                page: query.page,
                limit: query.limit,
            })
        })
    }

    fn update(&self, id: &str, update: UpdateUser) -> RepositoryFuture<'_, Option<User>> {
        let id = id.to_owned();
        Box::pin(async move {
            let mut users = self.lock();
            if let Some(email) = &update.email
                && users
                    .values()
                    .any(|existing| existing.id != id && existing.email == *email)
            {
                return Err(RepositoryError::DuplicateEmail);
            }
            let Some(user) = users.get_mut(&id) else {
                return Ok(None);
            };
            if let Some(full_name) = update.full_name {
                user.full_name = full_name;
            }
            if let Some(email) = update.email {
                user.email = email;
            }
            if let Some(platform_role) = update.platform_role {
                user.platform_role = platform_role;
            }
            if let Some(timezone) = update.timezone {
                user.timezone = timezone;
            }
            user.updated_at = timestamp_now();
            Ok(Some(user.clone()))
        })
    }

    fn deactivate(&self, id: &str) -> RepositoryFuture<'_, bool> {
        let id = id.to_owned();
        Box::pin(async move {
            let mut users = self.lock();
            let Some(user) = users.get_mut(&id) else {
                return Ok(false);
            };
            user.is_active = false;
            user.updated_at = timestamp_now();
            Ok(true)
        })
    }
}

fn generate_uuid_v4() -> Result<String, RepositoryError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| RepositoryError::Backend(format!("gagal membuat ID pengguna: {err}")))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex_lower(&bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::users::model::PlatformRole;

    fn new_user(email: &str, name: &str) -> NewUser {
        NewUser {
            full_name: name.to_owned(),
            email: email.to_owned(),
            password_hash: "hash".to_owned(),
            platform_role: PlatformRole::User,
            timezone: "Asia/Jakarta".to_owned(),
        }
    }

    #[test]
    fn creates_and_finds_users() {
        let repo = InMemoryUserRepository::new();
        let created =
            futures_block_on(repo.create(new_user("a@example.com", "A"))).expect("create");
        assert!(created.is_active);
        assert_eq!(created.id.len(), 36);
        assert!(!created.created_at.is_empty());
        assert_eq!(created.created_at, created.updated_at);
        assert_eq!(
            futures_block_on(repo.find_by_email("a@example.com"))
                .expect("find email")
                .map(|user| user.id),
            Some(created.id.clone())
        );
        assert!(
            futures_block_on(repo.find_by_id(&created.id))
                .expect("find id")
                .is_some()
        );
        assert!(
            futures_block_on(repo.find_by_id("tidak-ada"))
                .expect("find id")
                .is_none()
        );
    }

    #[test]
    fn rejects_duplicate_email() {
        let repo = InMemoryUserRepository::new();
        futures_block_on(repo.create(new_user("a@example.com", "A"))).expect("create");
        assert_eq!(
            futures_block_on(repo.create(new_user("a@example.com", "B"))),
            Err(RepositoryError::DuplicateEmail)
        );
    }

    #[test]
    fn lists_with_pagination_and_search() {
        let repo = InMemoryUserRepository::new();
        for index in 0..5 {
            futures_block_on(repo.create(new_user(
                &format!("user{index}@example.com"),
                &format!("Pengguna {index}"),
            )))
            .expect("create");
        }
        let page = futures_block_on(repo.list(UserListQuery {
            page: 2,
            limit: 2,
            search: None,
        }))
        .expect("list");
        assert_eq!(page.total, 5);
        assert_eq!(page.items.len(), 2);

        let searched = futures_block_on(repo.list(UserListQuery {
            page: 1,
            limit: 20,
            search: Some("user3@".to_owned()),
        }))
        .expect("search");
        assert_eq!(searched.total, 1);
        assert_eq!(searched.items[0].email, "user3@example.com");
    }

    #[test]
    fn updates_and_deactivates() {
        let repo = InMemoryUserRepository::new();
        let created =
            futures_block_on(repo.create(new_user("a@example.com", "A"))).expect("create");
        let updated = futures_block_on(repo.update(
            &created.id,
            UpdateUser {
                full_name: Some("Nama Baru".to_owned()),
                email: Some("baru@example.com".to_owned()),
                platform_role: Some(PlatformRole::Admin),
                timezone: Some("Asia/Makassar".to_owned()),
            },
        ))
        .expect("update")
        .expect("user ada");
        assert_eq!(updated.full_name, "Nama Baru");
        assert_eq!(updated.email, "baru@example.com");
        assert_eq!(updated.platform_role, PlatformRole::Admin);
        assert_eq!(updated.timezone, "Asia/Makassar");

        assert!(futures_block_on(repo.deactivate(&created.id)).expect("deactivate"));
        assert!(
            !futures_block_on(repo.find_by_id(&created.id))
                .expect("find")
                .expect("user")
                .is_active
        );
        assert!(!futures_block_on(repo.deactivate("tidak-ada")).expect("deactivate"));
    }

    fn futures_block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime test")
            .block_on(future)
    }
}
