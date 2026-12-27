//! Kontrak repository akses toko (SQLx/PostgreSQL + in-memory test).
//!
//! AXUM-08: operasi baca dan mutasi menggabungkan pemeriksaan keanggotaan
//! dengan akses data toko agar keputusan otorisasi tidak memakai hasil cek
//! yang sudah stale.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard};

use crate::users::model::{StoreMembership, StoreRole};

use super::model::{Store, StoreOrder};

pub type StoreRepositoryFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, StoreRepositoryError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreRepositoryError {
    Backend(String),
}

impl fmt::Display for StoreRepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(detail) => write!(f, "kesalahan repository toko: {detail}"),
        }
    }
}

impl std::error::Error for StoreRepositoryError {}

/// Hasil pembacaan toko beserta keanggotaan pemanggil dalam satu snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreReadOutcome {
    Found {
        store: Box<Store>,
        membership: Box<StoreMembership>,
    },
    /// Pengguna ada, tetapi tidak terdaftar di `store_members` untuk toko ini.
    NotMember,
    /// Akun pengguna tidak ada atau sudah dinonaktifkan.
    InactiveUser,
    /// Baris keanggotaan ada tetapi data toko tidak ditemukan (data tidak konsisten).
    StoreMissing,
}

/// Hasil mutasi toko yang sudah diotorisasi secara atomik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreUpdateOutcome {
    Updated {
        store: Box<Store>,
        membership: Box<StoreMembership>,
    },
    RoleDenied,
    NotMember,
    InactiveUser,
    StoreMissing,
}

/// Hasil pembacaan pesanan yang dibatasi oleh `store_id` dan keanggotaan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOrderReadOutcome {
    Found {
        order: Box<StoreOrder>,
        membership: Box<StoreMembership>,
    },
    NotMember,
    InactiveUser,
    /// Pesanan tidak ada, milik toko lain, atau datanya tidak konsisten.
    OrderMissing,
}

/// Kontrak repository akses toko; `store_members` adalah satu-satunya sumber
/// otoritatif keanggotaan/role toko.
pub trait StoreAccessRepository: Send + Sync {
    /// Baca toko + keanggotaan pemanggil dalam satu query/transaksi.
    fn get_store_for_member(
        &self,
        user_id: &str,
        store_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreReadOutcome>;

    /// Ubah nama toko hanya jika keanggotaan dan role yang diizinkan masih
    /// berlaku pada transaksi yang sama dengan UPDATE.
    fn update_store_name_for_roles(
        &self,
        user_id: &str,
        store_id: &str,
        name: &str,
        allowed_roles: &'static [StoreRole],
    ) -> StoreRepositoryFuture<'_, StoreUpdateOutcome>;

    /// Baca pesanan dengan filter `store_id` di query yang sama dengan
    /// pemeriksaan keanggotaan; pesanan toko lain tidak pernah diambil.
    fn get_order_for_member(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreOrderReadOutcome>;
}

#[derive(Default)]
struct InMemoryState {
    memberships: HashMap<(String, String), StoreMembership>,
    stores: HashMap<String, Store>,
    orders: HashMap<(String, String), StoreOrder>,
    inactive_users: HashSet<String>,
}

/// Repository in-memory atomik untuk `AppState::new` (test non-database/legacy).
#[derive(Default)]
pub struct InMemoryStoreAccessRepository {
    state: Mutex<InMemoryState>,
}

impl InMemoryStoreAccessRepository {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_store(&self, store: Store) {
        self.lock().stores.insert(store.id.clone(), store);
    }

    pub fn insert_membership(&self, membership: StoreMembership) {
        self.lock().memberships.insert(
            (membership.user_id.clone(), membership.store_id.clone()),
            membership,
        );
    }

    pub fn insert_order(&self, order: StoreOrder) {
        self.lock()
            .orders
            .insert((order.store_id.clone(), order.id.clone()), order);
    }

    pub fn set_user_inactive(&self, user_id: &str) {
        self.lock().inactive_users.insert(user_id.to_owned());
    }

    fn lock(&self) -> MutexGuard<'_, InMemoryState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl StoreAccessRepository for InMemoryStoreAccessRepository {
    fn get_store_for_member(
        &self,
        user_id: &str,
        store_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreReadOutcome> {
        let key = (user_id.to_owned(), store_id.to_owned());
        Box::pin(async move {
            let state = self.lock();
            if state.inactive_users.contains(&key.0) {
                return Ok(StoreReadOutcome::InactiveUser);
            }
            let Some(membership) = state.memberships.get(&key) else {
                return Ok(StoreReadOutcome::NotMember);
            };
            let Some(store) = state.stores.get(&key.1) else {
                return Ok(StoreReadOutcome::StoreMissing);
            };
            Ok(StoreReadOutcome::Found {
                store: Box::new(store.clone()),
                membership: Box::new(membership.clone()),
            })
        })
    }

    fn update_store_name_for_roles(
        &self,
        user_id: &str,
        store_id: &str,
        name: &str,
        allowed_roles: &'static [StoreRole],
    ) -> StoreRepositoryFuture<'_, StoreUpdateOutcome> {
        let key = (user_id.to_owned(), store_id.to_owned());
        let name = name.to_owned();
        Box::pin(async move {
            let mut state = self.lock();
            if state.inactive_users.contains(&key.0) {
                return Ok(StoreUpdateOutcome::InactiveUser);
            }
            let Some(membership) = state.memberships.get(&key) else {
                return Ok(StoreUpdateOutcome::NotMember);
            };
            if !allowed_roles.contains(&membership.role) {
                return Ok(StoreUpdateOutcome::RoleDenied);
            }
            let membership = membership.clone();
            let Some(store) = state.stores.get_mut(&key.1) else {
                return Ok(StoreUpdateOutcome::StoreMissing);
            };
            store.name = name;
            Ok(StoreUpdateOutcome::Updated {
                store: Box::new(store.clone()),
                membership: Box::new(membership),
            })
        })
    }

    fn get_order_for_member(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreOrderReadOutcome> {
        let key = (user_id.to_owned(), store_id.to_owned());
        let order_id = order_id.to_owned();
        Box::pin(async move {
            let state = self.lock();
            if state.inactive_users.contains(&key.0) {
                return Ok(StoreOrderReadOutcome::InactiveUser);
            }
            let Some(membership) = state.memberships.get(&key) else {
                return Ok(StoreOrderReadOutcome::NotMember);
            };
            let Some(order) = state.orders.get(&(key.1.clone(), order_id)) else {
                return Ok(StoreOrderReadOutcome::OrderMissing);
            };
            Ok(StoreOrderReadOutcome::Found {
                order: Box::new(order.clone()),
                membership: Box::new(membership.clone()),
            })
        })
    }
}

/// Fixture keanggotaan in-memory untuk unit test (bukan untuk produksi).
pub fn in_memory_membership(user_id: &str, store_id: &str, role: StoreRole) -> StoreMembership {
    StoreMembership {
        id: format!("membership-{user_id}-{store_id}"),
        user_id: user_id.to_owned(),
        store_id: store_id.to_owned(),
        role,
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        updated_at: "2026-01-01T00:00:00Z".to_owned(),
    }
}

/// Fixture toko in-memory untuk unit test (bukan untuk produksi).
pub fn in_memory_store(id: &str, name: &str) -> Store {
    Store {
        id: id.to_owned(),
        name: name.to_owned(),
        category_id: 1,
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        updated_at: "2026-01-01T00:00:00Z".to_owned(),
    }
}

/// Fixture pesanan in-memory untuk unit test (bukan untuk produksi).
pub fn in_memory_order(id: &str, store_id: &str) -> StoreOrder {
    StoreOrder {
        id: id.to_owned(),
        store_id: store_id.to_owned(),
        order_number: format!("INV-{}", id.chars().rev().take(6).collect::<String>()),
        status: "pending".to_owned(),
        payment_status: "unpaid".to_owned(),
        total_amount: 0,
    }
}
