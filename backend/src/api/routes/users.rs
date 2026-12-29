//! Route Axum `/api/v1/users`: pengelolaan akun oleh administrator.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::extract::{AdminUser, ApiJson, ApiQuery};
use crate::api::validate::validate_uuid;
use crate::users::dto::{
    CreateUserRequest, ListUsersParams, UpdateUserRequest, UserEnvelope, UserListResponse,
    UserResponse,
};
use crate::users::service::{self, CreateUserInput, ListUsersInput, UpdateUserInput};

pub async fn create(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    ApiJson(payload): ApiJson<CreateUserRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let user = service::create_user(
        state.users(),
        CreateUserInput {
            full_name: payload.full_name,
            email: payload.email,
            password: payload.password,
            platform_role: payload.platform_role.unwrap_or_default(),
            timezone: payload.timezone,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(UserEnvelope {
            user: UserResponse::from(&user),
        }),
    ))
}

pub async fn list(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    ApiQuery(params): ApiQuery<ListUsersParams>,
) -> Result<Json<UserListResponse>, ApiError> {
    let page = service::list_users(
        state.users(),
        ListUsersInput {
            page: params.page.unwrap_or(1),
            limit: params.limit.unwrap_or(service::DEFAULT_PAGE_LIMIT),
            search: params.search,
        },
    )
    .await?;
    Ok(Json(UserListResponse::from(page)))
}

pub async fn detail(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<String>,
) -> Result<Json<UserEnvelope>, ApiError> {
    let id = validate_uuid(&id, "id")?;
    let user = service::get_user(state.users(), &id).await?;
    Ok(Json(UserEnvelope {
        user: UserResponse::from(&user),
    }))
}

pub async fn update(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<String>,
    ApiJson(payload): ApiJson<UpdateUserRequest>,
) -> Result<Json<UserEnvelope>, ApiError> {
    let id = validate_uuid(&id, "id")?;
    let user = service::update_user(
        state.users(),
        &id,
        UpdateUserInput {
            full_name: payload.full_name,
            email: payload.email,
            platform_role: payload.platform_role,
            timezone: payload.timezone,
        },
    )
    .await?;
    Ok(Json(UserEnvelope {
        user: UserResponse::from(&user),
    }))
}

pub async fn delete(
    State(state): State<AppState>,
    AdminUser(_admin): AdminUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = validate_uuid(&id, "id")?;
    service::deactivate_user(state.users(), &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
