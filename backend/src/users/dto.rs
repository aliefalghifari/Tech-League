//! DTO request/response pengguna; tidak pernah memuat hash password.
//!
//! Field JSON memakai camelCase sesuai skema AXUM-04 (`full_name`,
//! `platform_role`, `is_active`, `created_at`, `updated_at`). Alias `name` dan
//! `role` diterima pada request untuk kompatibilitas kontrak transisi.

use serde::{Deserialize, Serialize};

use super::model::{PlatformRole, User, UserPage};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserResponse {
    pub id: String,
    pub full_name: String,
    pub email: String,
    pub platform_role: PlatformRole,
    pub is_active: bool,
    pub timezone: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&User> for UserResponse {
    fn from(user: &User) -> Self {
        Self {
            id: user.id.clone(),
            full_name: user.full_name.clone(),
            email: user.email.clone(),
            platform_role: user.platform_role,
            is_active: user.is_active,
            timezone: user.timezone.clone(),
            created_at: user.created_at.clone(),
            updated_at: user.updated_at.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UserEnvelope {
    pub user: UserResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserListResponse {
    pub items: Vec<UserResponse>,
    pub page: u32,
    pub limit: u32,
    pub total: usize,
}

impl From<UserPage> for UserListResponse {
    fn from(page: UserPage) -> Self {
        Self {
            items: page.items.iter().map(UserResponse::from).collect(),
            page: page.page,
            limit: page.limit,
            total: page.total,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateUserRequest {
    #[serde(rename = "fullName", alias = "name")]
    pub full_name: String,
    pub email: String,
    pub password: String,
    #[serde(default, rename = "platformRole", alias = "role")]
    pub platform_role: Option<PlatformRole>,
    #[serde(default)]
    pub timezone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserRequest {
    #[serde(default, rename = "fullName", alias = "name")]
    pub full_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default, rename = "platformRole", alias = "role")]
    pub platform_role: Option<PlatformRole>,
    #[serde(default)]
    pub timezone: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListUsersParams {
    pub page: Option<u32>,
    pub limit: Option<u32>,
    pub search: Option<String>,
}
