//! Route Axum FIN-04: transaksi finansial dan koreksi harga order.
//!
//! `storeId`, `transactionId`, dan `orderId` hanya berasal dari path.
//! Identitas pengguna dan timezone berasal dari `AuthenticatedUser`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, ApiQuery, AuthenticatedUser};
use crate::api::validate::validate_uuid;
use crate::financial_transactions::{
    CreateManualTransactionRequest, FinancialTransactionService, ListTransactionsParams,
    OrderFinancialCorrectionRequest, VoidTransactionRequest,
};

#[derive(Debug, Deserialize)]
pub struct StoreFinancialTransactionsPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreFinancialTransactionPath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "transactionId")]
    transaction_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreOrderFinancialCorrectionPath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "orderId")]
    order_id: String,
}

pub async fn list(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialTransactionsPath>,
    ApiQuery(params): ApiQuery<ListTransactionsParams>,
) -> Result<Json<crate::financial_transactions::dto::ListTransactionsResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = params.validate()?;
    let service = FinancialTransactionService::new(state.pool().clone());
    let body = service
        .list(&user.id, &user.timezone, &store_id, input)
        .await?;
    Ok(Json(body))
}

pub async fn detail(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialTransactionPath>,
) -> Result<Json<crate::financial_transactions::dto::TransactionDetailResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let transaction_id = validate_uuid(&path.transaction_id, "transactionId")?;
    let service = FinancialTransactionService::new(state.pool().clone());
    let body = service.detail(&user.id, &store_id, &transaction_id).await?;
    Ok(Json(body))
}

pub async fn create_manual(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialTransactionsPath>,
    ApiJson(payload): ApiJson<CreateManualTransactionRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = payload.into_input()?;
    let service = FinancialTransactionService::new(state.pool().clone());
    let body = service.create_manual(&user.id, &store_id, input).await?;
    Ok((StatusCode::CREATED, Json(body)))
}

pub async fn void(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreFinancialTransactionPath>,
    ApiJson(payload): ApiJson<VoidTransactionRequest>,
) -> Result<Json<crate::financial_transactions::dto::VoidTransactionResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let transaction_id = validate_uuid(&path.transaction_id, "transactionId")?;
    let reason = payload.into_reason()?;
    let service = FinancialTransactionService::new(state.pool().clone());
    let body = service
        .void_transaction(&user.id, &store_id, &transaction_id, reason)
        .await?;
    Ok(Json(body))
}

pub async fn correct_order(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreOrderFinancialCorrectionPath>,
    ApiJson(payload): ApiJson<OrderFinancialCorrectionRequest>,
) -> Result<Json<crate::financial_transactions::dto::OrderFinancialCorrectionResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let order_id = validate_uuid(&path.order_id, "orderId")?;
    let input = payload.into_input()?;
    let service = FinancialTransactionService::new(state.pool().clone());
    let body = service
        .correct_order(&user.id, &store_id, &order_id, input)
        .await?;
    Ok(Json(body))
}
