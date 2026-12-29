//! Route Axum FIN-03A: template dan reminder pengeluaran tetap (tenant-scoped).
//!
//! `storeId`, `templateId`, dan `reminderId` hanya diambil dari path. Timezone
//! pengguna diambil dari profil `AuthenticatedUser` hasil verifikasi JWT +
//! repository pengguna, bukan dari header/IP/query.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{ApiJson, ApiQuery, AuthenticatedUser};
use crate::api::validate::validate_uuid;
use crate::fixed_expenses::{
    ConfirmReminderRequest, CreateTemplateRequest, FixedExpenseService, ReminderListParams,
    ReminderListResponse, ReminderResponse, TemplateListResponse, TemplateResponse,
    UpdateTemplateRequest,
};

#[derive(Debug, Deserialize)]
pub struct StoreTemplatesPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreTemplatePath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "templateId")]
    template_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreRemindersPath {
    #[serde(rename = "storeId")]
    store_id: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreReminderPath {
    #[serde(rename = "storeId")]
    store_id: String,
    #[serde(rename = "reminderId")]
    reminder_id: String,
}

pub async fn list_templates(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatesPath>,
) -> Result<Json<TemplateListResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let service = FixedExpenseService::new(state.pool().clone());
    let body = service.list_templates(&user.id, &store_id).await?;
    Ok(Json(body))
}

pub async fn create_template(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatesPath>,
    ApiJson(payload): ApiJson<CreateTemplateRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let input = payload.into_input()?;
    let service = FixedExpenseService::new(state.pool().clone());
    let template = service.create_template(&user.id, &store_id, input).await?;
    Ok((StatusCode::CREATED, Json(template)))
}

pub async fn detail_template(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatePath>,
) -> Result<Json<TemplateResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let template_id = validate_uuid(&path.template_id, "templateId")?;
    let service = FixedExpenseService::new(state.pool().clone());
    let template = service
        .get_template(&user.id, &store_id, &template_id)
        .await?;
    Ok(Json(template))
}

pub async fn update_template(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatePath>,
    ApiJson(payload): ApiJson<UpdateTemplateRequest>,
) -> Result<Json<TemplateResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let template_id = validate_uuid(&path.template_id, "templateId")?;
    let input = payload.into_update()?;
    let service = FixedExpenseService::new(state.pool().clone());
    let template = service
        .update_template(&user.id, &store_id, &template_id, input)
        .await?;
    Ok(Json(template))
}

pub async fn activate_template(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatePath>,
) -> Result<Json<TemplateResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let template_id = validate_uuid(&path.template_id, "templateId")?;
    let service = FixedExpenseService::new(state.pool().clone());
    let template = service
        .set_template_active(&user.id, &store_id, &template_id, true)
        .await?;
    Ok(Json(template))
}

pub async fn deactivate_template(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreTemplatePath>,
) -> Result<Json<TemplateResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let template_id = validate_uuid(&path.template_id, "templateId")?;
    let service = FixedExpenseService::new(state.pool().clone());
    let template = service
        .set_template_active(&user.id, &store_id, &template_id, false)
        .await?;
    Ok(Json(template))
}

pub async fn list_reminders(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreRemindersPath>,
    ApiQuery(params): ApiQuery<ReminderListParams>,
) -> Result<Json<ReminderListResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let status = params.validate()?;
    let service = FixedExpenseService::new(state.pool().clone());
    let body = service
        .list_reminders(&user.id, &user.timezone, &store_id, status)
        .await?;
    Ok(Json(body))
}

pub async fn detail_reminder(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreReminderPath>,
) -> Result<Json<ReminderResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let reminder_id = validate_uuid(&path.reminder_id, "reminderId")?;
    let service = FixedExpenseService::new(state.pool().clone());
    let reminder = service
        .get_reminder(&user.id, &user.timezone, &store_id, &reminder_id)
        .await?;
    Ok(Json(reminder))
}

pub async fn confirm_reminder(
    State(state): State<AppState>,
    AuthenticatedUser(user): AuthenticatedUser,
    Path(path): Path<StoreReminderPath>,
    ApiJson(payload): ApiJson<ConfirmReminderRequest>,
) -> Result<Json<ReminderResponse>, ApiError> {
    let store_id = validate_uuid(&path.store_id, "storeId")?;
    let reminder_id = validate_uuid(&path.reminder_id, "reminderId")?;
    let input = payload.into_input()?;
    let service = FixedExpenseService::new(state.pool().clone());
    let reminder = service
        .confirm_reminder(&user.id, &user.timezone, &store_id, &reminder_id, input)
        .await?;
    Ok(Json(reminder))
}
