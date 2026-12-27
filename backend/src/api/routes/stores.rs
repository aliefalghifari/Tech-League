//! Route Axum `/api/v1/stores`: akses sumber daya toko terotorisasi (AXUM-07/08/09).
//!
//! `storeId` hanya diambil dari path; body/query tidak dapat menggantinya.
//! Keanggotaan dan role toko selalu diperiksa ulang di backend dari `store_members`.

use axum::Json;
use axum::extract::State;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, VerifiedStore};
use crate::stores::StoreAuthorizationService;
use crate::stores::dto::{
    StoreDetailResponse, StoreEnvelope, StoreMembershipResponse, StoreResponse, UpdateStoreRequest,
};

pub async fn detail(
    VerifiedStore { context, store }: VerifiedStore,
) -> Result<Json<StoreDetailResponse>, ApiError> {
    Ok(Json(StoreDetailResponse {
        store: StoreResponse::from(&store),
        membership: StoreMembershipResponse { role: context.role },
    }))
}

pub async fn update(
    State(state): State<AppState>,
    VerifiedStore { context, .. }: VerifiedStore,
    ApiJson(payload): ApiJson<UpdateStoreRequest>,
) -> Result<Json<StoreEnvelope>, ApiError> {
    let service = StoreAuthorizationService::new(state.store_access());
    let store = service
        .update_store_authorized(&context, &payload.name)
        .await?;
    Ok(Json(StoreEnvelope {
        store: StoreResponse::from(&store),
    }))
}
