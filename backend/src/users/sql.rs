//! Pemetaan baris SQL pengguna bersama repository PostgreSQL dan refresh session.

use sqlx::Row;
use sqlx::postgres::PgRow;

use super::model::{PlatformRole, User};
use super::repository::RepositoryError;

/// Kolom pengguna dengan alias tabel `u` dan timestamp RFC3339 UTC berbentuk teks.
pub(crate) const USER_COLUMNS: &str = "u.id::text AS id, u.full_name, u.email, u.password_hash, \
    u.platform_role, u.is_active, u.timezone, \
    to_char(u.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(u.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

pub(crate) fn map_user_row(row: &PgRow) -> Result<User, RepositoryError> {
    let id: String = row
        .try_get("id")
        .map_err(|err| RepositoryError::Backend(format!("kolom id pengguna tidak valid: {err}")))?;
    let full_name: String = row.try_get("full_name").map_err(|err| {
        RepositoryError::Backend(format!("kolom full_name pengguna tidak valid: {err}"))
    })?;
    let email: String = row.try_get("email").map_err(|err| {
        RepositoryError::Backend(format!("kolom email pengguna tidak valid: {err}"))
    })?;
    let password_hash: String = row.try_get("password_hash").map_err(|err| {
        RepositoryError::Backend(format!("kolom password_hash pengguna tidak valid: {err}"))
    })?;
    let platform_role_raw: String = row.try_get("platform_role").map_err(|err| {
        RepositoryError::Backend(format!("kolom platform_role pengguna tidak valid: {err}"))
    })?;
    let platform_role = PlatformRole::parse(&platform_role_raw)
        .ok_or_else(|| RepositoryError::Backend("platform_role pengguna tidak valid".to_owned()))?;
    let is_active: bool = row.try_get("is_active").map_err(|err| {
        RepositoryError::Backend(format!("kolom is_active pengguna tidak valid: {err}"))
    })?;
    let timezone: String = row.try_get("timezone").map_err(|err| {
        RepositoryError::Backend(format!("kolom timezone pengguna tidak valid: {err}"))
    })?;
    let created_at: String = row.try_get("created_at").map_err(|err| {
        RepositoryError::Backend(format!("kolom created_at pengguna tidak valid: {err}"))
    })?;
    let updated_at: String = row.try_get("updated_at").map_err(|err| {
        RepositoryError::Backend(format!("kolom updated_at pengguna tidak valid: {err}"))
    })?;
    Ok(User {
        id,
        full_name,
        email,
        password_hash,
        platform_role,
        is_active,
        timezone,
        created_at,
        updated_at,
    })
}
