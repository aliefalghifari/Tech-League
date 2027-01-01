//! Route Axum FIN-07: kategori finansial toko.
//!
//! `storeId` dan `categoryId` hanya berasal dari path; identitas pengguna
//! berasal dari `AuthenticatedUser` (JWT + repository pengguna aktif).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, ApiQuery, AuthenticatedUser};
use crate::api::validate::validate_uuid;
use crate::financial_categories::{
    CreateFinancialCategoryRequest, FinancialCategoryService, ListCategoriesParams,
    UpdateFinancialCategoryRequest,
};

#[derive(Debug, Deserialize)]
pub struct StoreFinancialCategoriesPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreFinancialCategoryPath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "categoryId")]
    category_id: String,
}

pub async fn list(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialCategoriesPath>,
    ApiQuery(params): ApiQuery<ListCategoriesParams>,
) -> Result<Json<crate::financial_categories::dto::ListFinancialCategoriesResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let filter = params.validate()?;
    let service = FinancialCategoryService::new(state.pool().clone());
    let body = service.list(&user.id, &store_id, filter).await?;
    Ok(Json(body))
}

pub async fn create(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialCategoriesPath>,
    ApiJson(payload): ApiJson<CreateFinancialCategoryRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = payload.into_input()?;
    let service = FinancialCategoryService::new(state.pool().clone());
    let body = service.create(&user.id, &store_id, input).await?;
    Ok((StatusCode::CREATED, Json(body)))
}

pub async fn rename(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialCategoryPath>,
    ApiJson(payload): ApiJson<UpdateFinancialCategoryRequest>,
) -> Result<Json<crate::financial_categories::dto::FinancialCategoryEnvelope>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let category_id = validate_uuid(&path.category_id, "categoryId")?;
    let name = payload.into_name()?;
    let service = FinancialCategoryService::new(state.pool().clone());
    let body = service
        .rename(&user.id, &store_id, &category_id, name)
        .await?;
    Ok(Json(body))
}

pub async fn activate(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialCategoryPath>,
) -> Result<Json<crate::financial_categories::dto::FinancialCategoryEnvelope>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let category_id = validate_uuid(&path.category_id, "categoryId")?;
    let service = FinancialCategoryService::new(state.pool().clone());
    let body = service
        .set_active(&user.id, &store_id, &category_id, true)
        .await?;
    Ok(Json(body))
}

pub async fn deactivate(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialCategoryPath>,
) -> Result<Json<crate::financial_categories::dto::FinancialCategoryEnvelope>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let category_id = validate_uuid(&path.category_id, "categoryId")?;
    let service = FinancialCategoryService::new(state.pool().clone());
    let body = service
        .set_active(&user.id, &store_id, &category_id, false)
        .await?;
    Ok(Json(body))
}
