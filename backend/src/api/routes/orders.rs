//! Route Axum `/api/v1/stores/{storeId}/orders`: order terotorisasi tenant (AXUM-10).
//!
//! `storeId`/`orderId` hanya berasal dari path. Identitas user berasal dari JWT
//! (`AuthenticatedUser`); role toko selalu diverifikasi dari `store_members`
//! di transaksi yang sama dengan query/mutasi order.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::Value;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, ApiQuery, AuthenticatedUser};
use crate::api::validate::validate_uuid;
use crate::orders::{CreateOrderRequest, ListOrdersParams, OrderService, UpdateOrderRequest};

#[derive(Debug, Deserialize)]
pub struct StoreOrdersPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreOrderPath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "orderId")]
    order_id: String,
}

pub async fn list(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreOrdersPath>,
    ApiQuery(params): ApiQuery<ListOrdersParams>,
) -> Result<Json<Value>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let query = params.validate()?;
    let service = OrderService::new(state.pool().clone());
    let body = service.list(&user.id, &store_id, query).await?;
    Ok(Json(body))
}

pub async fn create(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreOrdersPath>,
    ApiJson(payload): ApiJson<CreateOrderRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = payload.into_new_order()?;
    let service = OrderService::new(state.pool().clone());
    let order = service.create(&user.id, &store_id, input).await?;
    Ok((StatusCode::CREATED, Json(order)))
}

pub async fn detail(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreOrderPath>,
) -> Result<Json<Value>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let order_id = validate_uuid(&path.order_id, "orderId")?;
    let service = OrderService::new(state.pool().clone());
    let order = service.detail(&user.id, &store_id, &order_id).await?;
    Ok(Json(order))
}

pub async fn update(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreOrderPath>,
    ApiJson(payload): ApiJson<UpdateOrderRequest>,
) -> Result<Json<Value>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let order_id = validate_uuid(&path.order_id, "orderId")?;
    let input = payload.into_update_order()?;
    let service = OrderService::new(state.pool().clone());
    let order = service
        .update(&user.id, &store_id, &order_id, input)
        .await?;
    Ok(Json(order))
}
