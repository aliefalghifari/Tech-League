//! Route Axum FIN-05: daftar dan pembuatan akun finansial toko.
//!
//! `storeId` hanya berasal dari path; identitas pengguna berasal dari
//! `AuthenticatedUser` (JWT + repository pengguna aktif).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, ApiQuery, AuthenticatedUser};
use crate::api::validate::validate_uuid;
use crate::financial_accounts::{
    CreateFinancialAccountRequest, FinancialAccountService, ListAccountsParams,
};

#[derive(Debug, Deserialize)]
pub struct StoreFinancialAccountsPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

pub async fn list(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialAccountsPath>,
    ApiQuery(params): ApiQuery<ListAccountsParams>,
) -> Result<Json<crate::financial_accounts::dto::ListFinancialAccountsResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let is_active = params.validate()?;
    let service = FinancialAccountService::new(state.pool().clone());
    let body = service.list(&user.id, &store_id, is_active).await?;
    Ok(Json(body))
}

pub async fn create(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialAccountsPath>,
    ApiJson(payload): ApiJson<CreateFinancialAccountRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = payload.into_input()?;
    let service = FinancialAccountService::new(state.pool().clone());
    let body = service.create(&user.id, &store_id, input).await?;
    Ok((StatusCode::CREATED, Json(body)))
}
