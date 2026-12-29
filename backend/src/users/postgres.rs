//! Repository pengguna berbasis SQLx/PostgreSQL (AXUM-06).
//!
//! Semua query parameterized dan memakai pool bersama `SqlxPool` dari `AppState`.

use std::sync::Arc;

use sqlx::Row;

use crate::db::sqlx_pool::SqlxPool;

use super::model::{NewUser, PlatformRole, UpdateUser, User, UserListQuery, UserPage};
use super::repository::{RepositoryError, RepositoryFuture, UserRepository};
use super::sql::{USER_COLUMNS, map_user_row};
use super::validation::is_uuid;

const MAX_ERROR_DETAIL_CHARS: usize = 300;

pub struct PostgresUserRepository {
    pool: Arc<SqlxPool>,
}

impl PostgresUserRepository {
    pub fn new(pool: Arc<SqlxPool>) -> Self {
        Self { pool }
    }

    fn pool(&self) -> &sqlx::PgPool {
        self.pool.pool()
    }
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("23505"))
}

fn is_invalid_timezone(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("22023"))
}

async fn timezone_exists(pool: &sqlx::PgPool, timezone: &str) -> Result<bool, RepositoryError> {
    let row = sqlx::query("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1) AS ok")
        .bind(timezone)
        .fetch_one(pool)
        .await
        .map_err(map_sqlx_error)?;
    row.try_get("ok")
        .map_err(|err| RepositoryError::Backend(format!("cek timezone gagal: {err}")))
}

fn sanitize_detail(detail: &str) -> String {
    let sanitized = detail.trim();
    if sanitized.chars().count() > MAX_ERROR_DETAIL_CHARS {
        let mut truncated: String = sanitized.chars().take(MAX_ERROR_DETAIL_CHARS).collect();
        truncated.push('…');
        truncated
    } else {
        sanitized.to_owned()
    }
}

fn map_sqlx_error(err: sqlx::Error) -> RepositoryError {
    if is_unique_violation(&err) {
        return RepositoryError::DuplicateEmail;
    }
    if is_invalid_timezone(&err) {
        return RepositoryError::InvalidTimezone;
    }
    RepositoryError::Backend(format!(
        "query pengguna gagal: {}",
        sanitize_detail(&err.to_string())
    ))
}

fn escape_like(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

impl UserRepository for PostgresUserRepository {
    fn find_by_email(&self, email: &str) -> RepositoryFuture<'_, Option<User>> {
        let email = email.to_owned();
        Box::pin(async move {
            let sql = format!("SELECT {USER_COLUMNS} FROM users u WHERE u.email = $1 LIMIT 1");
            let row = sqlx::query(&sql)
                .bind(&email)
                .fetch_optional(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            row.as_ref().map(map_user_row).transpose()
        })
    }

    fn find_by_id(&self, id: &str) -> RepositoryFuture<'_, Option<User>> {
        let id = id.to_owned();
        Box::pin(async move {
            if !is_uuid(&id) {
                return Ok(None);
            }
            let sql = format!("SELECT {USER_COLUMNS} FROM users u WHERE u.id = $1::uuid LIMIT 1");
            let row = sqlx::query(&sql)
                .bind(&id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            row.as_ref().map(map_user_row).transpose()
        })
    }

    fn create(&self, user: NewUser) -> RepositoryFuture<'_, User> {
        Box::pin(async move {
            if !timezone_exists(self.pool(), &user.timezone).await? {
                return Err(RepositoryError::InvalidTimezone);
            }
            let sql = format!(
                "INSERT INTO users AS u \
                    (full_name, email, password_hash, platform_role, is_active, timezone) \
                 VALUES ($1, $2, $3, $4, true, $5) RETURNING {USER_COLUMNS}"
            );
            let row = sqlx::query(&sql)
                .bind(&user.full_name)
                .bind(&user.email)
                .bind(&user.password_hash)
                .bind(user.platform_role.as_str())
                .bind(&user.timezone)
                .fetch_one(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            map_user_row(&row)
        })
    }

    fn list(&self, query: UserListQuery) -> RepositoryFuture<'_, UserPage> {
        Box::pin(async move {
            let needle = query
                .search
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| format!("%{}%", escape_like(&value.to_lowercase())));
            let filter_sql = "($1::text IS NULL OR lower(u.full_name) LIKE $1 ESCAPE '\\' \
                              OR lower(u.email) LIKE $1 ESCAPE '\\')";

            let count_sql =
                format!("SELECT count(*)::bigint AS total FROM users u WHERE {filter_sql}");
            let count_row = sqlx::query(&count_sql)
                .bind(needle.as_deref())
                .fetch_one(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            let total: i64 = count_row
                .try_get("total")
                .map_err(|err| RepositoryError::Backend(format!("hitung pengguna gagal: {err}")))?;

            let offset = i64::from(query.page.saturating_sub(1)) * i64::from(query.limit);
            let list_sql = format!(
                "SELECT {USER_COLUMNS} FROM users u WHERE {filter_sql} \
                 ORDER BY u.id ASC LIMIT $2 OFFSET $3"
            );
            let rows = sqlx::query(&list_sql)
                .bind(needle.as_deref())
                .bind(i64::from(query.limit))
                .bind(offset)
                .fetch_all(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            let items = rows
                .iter()
                .map(map_user_row)
                .collect::<Result<Vec<_>, RepositoryError>>()?;
            Ok(UserPage {
                items,
                total: usize::try_from(total).unwrap_or(0),
                page: query.page,
                limit: query.limit,
            })
        })
    }

    fn update(&self, id: &str, update: UpdateUser) -> RepositoryFuture<'_, Option<User>> {
        let id = id.to_owned();
        Box::pin(async move {
            if !is_uuid(&id) {
                return Ok(None);
            }
            if let Some(timezone) = update.timezone.as_deref()
                && !timezone_exists(self.pool(), timezone).await?
            {
                return Err(RepositoryError::InvalidTimezone);
            }
            let sql = format!(
                "UPDATE users AS u SET \
                    full_name = COALESCE($2, u.full_name), \
                    email = COALESCE($3, u.email), \
                    platform_role = COALESCE($4, u.platform_role), \
                    timezone = COALESCE($5, u.timezone), \
                    updated_at = now() \
                 WHERE u.id = $1::uuid RETURNING {USER_COLUMNS}"
            );
            let role = update.platform_role.map(PlatformRole::as_str);
            let row = sqlx::query(&sql)
                .bind(&id)
                .bind(update.full_name.as_deref())
                .bind(update.email.as_deref())
                .bind(role)
                .bind(update.timezone.as_deref())
                .fetch_optional(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            row.as_ref().map(map_user_row).transpose()
        })
    }

    fn deactivate(&self, id: &str) -> RepositoryFuture<'_, bool> {
        let id = id.to_owned();
        Box::pin(async move {
            if !is_uuid(&id) {
                return Ok(false);
            }
            let row = sqlx::query(
                "UPDATE users AS u SET is_active = false, updated_at = now() \
                 WHERE u.id = $1::uuid RETURNING u.id::text AS id",
            )
            .bind(&id)
            .fetch_optional(self.pool())
            .await
            .map_err(map_sqlx_error)?;
            Ok(row.is_some())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_wildcards() {
        assert_eq!(escape_like("100%_a\\b"), "100\\%\\_a\\\\b");
        assert_eq!(escape_like("alief"), "alief");
    }

    #[test]
    fn sanitizes_long_error_detail() {
        let long = "x".repeat(MAX_ERROR_DETAIL_CHARS + 10);
        let sanitized = sanitize_detail(&long);
        assert_eq!(sanitized.chars().count(), MAX_ERROR_DETAIL_CHARS + 1);
    }
}
