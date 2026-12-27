//! DTO request/response toko; identitas toko selalu berasal dari path, bukan body.

use serde::{Deserialize, Serialize};

use crate::users::StoreRole;

use super::model::Store;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreResponse {
    pub id: String,
    pub name: String,
    pub category_id: i16,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&Store> for StoreResponse {
    fn from(store: &Store) -> Self {
        Self {
            id: store.id.clone(),
            name: store.name.clone(),
            category_id: store.category_id,
            created_at: store.created_at.clone(),
            updated_at: store.updated_at.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct StoreMembershipResponse {
    pub role: StoreRole,
}

#[derive(Debug, Serialize)]
pub struct StoreDetailResponse {
    pub store: StoreResponse,
    pub membership: StoreMembershipResponse,
}

#[derive(Debug, Serialize)]
pub struct StoreEnvelope {
    pub store: StoreResponse,
}

/// Field asing (termasuk `storeId`/`role`) ditolak agar identitas toko dan role
/// tidak dapat dimanipulasi lewat body request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateStoreRequest {
    pub name: String,
}

/// Request pembuatan toko oleh user terautentikasi.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateStoreRequest {
    pub name: String,
    pub category_id: i16,
}
