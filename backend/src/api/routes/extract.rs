//! Extractor Axum: body/query JSON yang konsisten, autentikasi Bearer, dan guard admin.

use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request};
use axum::http::StatusCode;
use axum::http::header::{AUTHORIZATION, HeaderMap};
use axum::http::request::Parts;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::stores::{Store, StoreAuthorizationService, StoreContext};
use crate::users::{PlatformRole, User};

/// `Json` dengan rejection yang dipetakan ke error envelope API.
pub struct ApiJson<T>(pub T);

impl<T, S> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                if rejection.status() == StatusCode::UNSUPPORTED_MEDIA_TYPE {
                    Err(ApiError::unsupported_media_type())
                } else {
                    Err(ApiError::validation(
                        "Body JSON tidak valid atau berisi field yang tidak diizinkan.",
                    ))
                }
            }
        }
    }
}

/// `Query` dengan rejection yang dipetakan ke error envelope API.
pub struct ApiQuery<T>(pub T);

impl<T, S> FromRequestParts<S> for ApiQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(value)| Self(value))
            .map_err(|_| ApiError::validation("Parameter query tidak valid."))
    }
}

/// Pengguna terautentikasi dari JWT Bearer; identitas tidak pernah diambil dari body/query.
pub struct AuthenticatedUser(pub User);

impl FromRequestParts<AppState> for AuthenticatedUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = bearer_token(&parts.headers)?;
        let claims = state
            .jwt()
            .verify(token)
            .map_err(|_| ApiError::unauthenticated("Token tidak valid atau sudah berakhir."))?;
        // Token tanpa platform role (mis. token legacy) tidak boleh lolos ke
        // endpoint platform; role `owner`/`staff` sudah ditolak saat verifikasi.
        let Some(claim_role) = claims.role else {
            return Err(ApiError::unauthenticated(
                "Token tidak memuat role platform yang valid.",
            ));
        };
        let user = state
            .users()
            .find_by_id(&claims.sub)
            .await
            .map_err(|err| ApiError::internal(err.to_string()))?;
        match user {
            Some(user) if user.is_active && user.platform_role == claim_role => Ok(Self(user)),
            _ => Err(ApiError::unauthenticated(
                "Token tidak valid atau sudah berakhir.",
            )),
        }
    }
}

/// Guard endpoint administratif; middleware penuh menyusul pada tiket terpisah.
pub struct AdminUser(pub User);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let AuthenticatedUser(user) = AuthenticatedUser::from_request_parts(parts, state).await?;
        if user.platform_role != PlatformRole::Admin {
            return Err(ApiError::forbidden(
                "Hanya administrator yang dapat mengakses endpoint ini.",
            ));
        }
        Ok(Self(user))
    }
}

#[derive(Debug, Deserialize)]
struct StorePathParams {
    #[serde(rename = "storeId")]
    store_id: String,
}

/// Hasil verifikasi toko untuk handler: `StoreContext` dibangun setelah
/// `AuthenticatedUser` (JWT) dan `store_members` (database) diperiksa.
/// `storeId` selalu diambil dari nested route `/api/v1/stores/{storeId}/...`.
pub struct VerifiedStore {
    pub context: StoreContext,
    pub store: Store,
}

impl FromRequestParts<AppState> for VerifiedStore {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let AuthenticatedUser(user) = AuthenticatedUser::from_request_parts(parts, state).await?;
        let Path(params) = Path::<StorePathParams>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::validation("Parameter path tidak valid."))?;
        let service = StoreAuthorizationService::new(state.store_access());
        let (context, store) = service.get_store(&user, &params.store_id).await?;
        Ok(Self { context, store })
    }
}

fn bearer_token(headers: &HeaderMap) -> Result<&str, ApiError> {
    let header = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| ApiError::unauthenticated("Token akses diperlukan."))?;
    let mut parts = header.splitn(2, ' ');
    let (Some(scheme), Some(token)) = (parts.next(), parts.next()) else {
        return Err(ApiError::unauthenticated("Token akses tidak valid."));
    };
    let token = token.trim();
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return Err(ApiError::unauthenticated("Token akses tidak valid."));
    }
    Ok(token)
}
