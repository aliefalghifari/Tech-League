//! Domain toko dan otorisasi keanggotaan toko (AXUM-07/08).
//!
//! `store_members` adalah satu-satunya sumber otoritatif untuk role toko
//! (`owner`/`staff`); kolom legacy `users.store_id`/`users.role` tidak dipakai.

pub mod creation;
pub mod dto;
pub mod model;
pub mod postgres;
pub mod repository;
pub mod service;

pub use creation::{CreateStoreInput, create_store};
pub use dto::{
    CreateStoreRequest, StoreDetailResponse, StoreEnvelope, StoreMembershipResponse, StoreResponse,
    UpdateStoreRequest,
};
pub use model::{Store, StoreContext, StoreOrder};
pub use postgres::PostgresStoreAccessRepository;
pub use repository::{
    InMemoryStoreAccessRepository, StoreAccessRepository, StoreOrderReadOutcome, StoreReadOutcome,
    StoreRepositoryError, StoreRepositoryFuture, StoreUpdateOutcome,
};
pub use service::{
    StoreAction, StoreAuthorizationService, allowed_roles, get_store, role_allows, update_store,
};
