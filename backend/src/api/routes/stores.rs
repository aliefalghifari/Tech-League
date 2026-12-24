//! Route Axum `/api/v1/stores`: akses sumber daya toko terotorisasi (AXUM-07).
//!
//! `storeId` hanya diambil dari path; body/query tidak dapat menggantinya.
//! Keanggotaan dan role toko selalu diperiksa ulang di backend dari `store_members`.

use axum::Json;
use axum::extract::{Path, State};

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, AuthenticatedUser};
use crate::stores::dto::{
    StoreDetailResponse, StoreEnvelope, StoreMembershipResponse, StoreResponse, UpdateStoreRequest,
};
use crate::stores::service;

pub async fn detail(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(store_id): Path<String>,
) -> Result<Json<StoreDetailResponse>, ApiError> {
    let (store, membership) = service::get_store(state.store_access(), &user, &store_id).await?;
    Ok(Json(StoreDetailResponse {
        store: StoreResponse::from(&store),
        membership: StoreMembershipResponse {
            role: membership.role,
        },
    }))
}

pub async fn update(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(store_id): Path<String>,
    ApiJson(payload): ApiJson<UpdateStoreRequest>,
) -> Result<Json<StoreEnvelope>, ApiError> {
    let store =
        service::update_store(state.store_access(), &user, &store_id, &payload.name).await?;
    Ok(Json(StoreEnvelope {
        store: StoreResponse::from(&store),
    }))
}
