//! Route Axum `/api/v1/auth`: registrasi publik, login, profil, logout, refresh.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::api::routes::cookie;
use crate::api::routes::extract::{ApiJson, AuthenticatedUser};
use crate::auth::account::{self, LoginInput, RegisterInput};
use crate::auth::dto::{
    LoginRequest, LoginResponse, MeResponse, RegisterRequest, RegisterResponse,
};
use crate::auth::session as refresh_session;
use crate::users::dto::UserResponse;

pub async fn register(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    ApiJson(payload): ApiJson<RegisterRequest>,
) -> Result<impl IntoResponse, ApiError> {
    state.check_rate_limit("register", &addr.ip().to_string())?;
    let user = account::register(
        state.users(),
        RegisterInput {
            full_name: payload.full_name,
            email: payload.email,
            password: payload.password,
            timezone: payload.timezone,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(RegisterResponse {
            message: "Registrasi berhasil.",
            user: UserResponse::from(&user),
        }),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    ApiJson(payload): ApiJson<LoginRequest>,
) -> Result<Response, ApiError> {
    state.check_rate_limit("login", &addr.ip().to_string())?;
    let session = account::login(
        state.users(),
        state.jwt(),
        LoginInput {
            email: payload.email,
            password: payload.password,
        },
    )
    .await?;
    let mut response = Json(LoginResponse {
        access_token: session.token,
        token_type: "Bearer",
        expires_in: session.expires_in,
        user: UserResponse::from(&session.user),
    })
    .into_response();
    if let Some(pool) = state.sqlx_pool() {
        let ttl = state.refresh_token_ttl_secs();
        let refresh_token = refresh_session::create(pool, &session.user.id, ttl).await?;
        if let Some(cookie_header) = cookie::set(&refresh_token, ttl, state.cookie_secure()) {
            response
                .headers_mut()
                .insert(header::SET_COOKIE, cookie_header);
        }
    }
    Ok(response)
}

pub async fn me(AuthenticatedUser(user): AuthenticatedUser) -> Json<MeResponse> {
    Json(MeResponse {
        user: UserResponse::from(&user),
    })
}

/// Cabut refresh session (bila cookie ada) dan bersihkan cookie `scm_refresh`.
pub async fn logout(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(pool) = state.sqlx_pool()
        && let Some(token) = cookie::read(&headers)
    {
        refresh_session::revoke(pool, &token, &user.0.id).await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Some(cleared) = cookie::clear(state.cookie_secure()) {
        response.headers_mut().insert(header::SET_COOKIE, cleared);
    }
    Ok(response)
}

/// Terbitkan access token baru dari refresh session aktif dan rotasi cookie.
pub async fn refresh(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    state.check_rate_limit("refresh", &addr.ip().to_string())?;
    let pool = state
        .sqlx_pool()
        .ok_or_else(|| ApiError::service_unavailable("Sesi refresh belum tersedia."))?;
    let token = cookie::read(&headers).ok_or_else(|| {
        ApiError::unauthenticated("Sesi refresh tidak valid atau sudah berakhir.")
    })?;
    let ttl = state.refresh_token_ttl_secs();
    let (user, new_refresh) = refresh_session::rotate(pool, &token, ttl).await?;
    let issued = state
        .jwt()
        .issue_user(&user.id, user.platform_role)
        .map_err(|err| ApiError::internal(format!("gagal membuat token: {err}")))?;
    let mut response = Json(LoginResponse {
        access_token: issued.token,
        token_type: "Bearer",
        expires_in: state.jwt().ttl_secs(),
        user: UserResponse::from(&user),
    })
    .into_response();
    if let Some(cookie_header) = cookie::set(&new_refresh, ttl, state.cookie_secure()) {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, cookie_header);
    }
    Ok(response)
}
