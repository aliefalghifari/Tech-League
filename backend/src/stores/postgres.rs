//! Repository akses toko berbasis SQLx/PostgreSQL (AXUM-07/08).
//!
//! Query selalu parameterized. Keanggotaan hanya dibaca dari `store_members`;
//! kolom legacy `users.store_id`/`users.role` tidak pernah dipakai.
//!
//! AXUM-08: mutasi toko menjalankan lock baris `users` (FOR SHARE) lalu
//! `store_members` (FOR UPDATE) dan UPDATE `stores` dalam satu transaksi,
//! sehingga revocation/role change konkuren memiliki urutan yang terdefinisi.

use std::sync::Arc;

use sqlx::Row;
use sqlx::postgres::PgRow;

use crate::db::sqlx_pool::SqlxPool;
use crate::users::model::{StoreMembership, StoreRole};
use crate::users::validation::is_uuid;

use super::model::{Store, StoreOrder};
use super::repository::{
    StoreAccessRepository, StoreOrderReadOutcome, StoreReadOutcome, StoreRepositoryError,
    StoreRepositoryFuture, StoreUpdateOutcome,
};

const MAX_ERROR_DETAIL_CHARS: usize = 300;

const STORE_COLUMNS: &str = "s.id::text AS id, s.name, s.category_id, \
    to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(s.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

const MEMBERSHIP_COLUMNS: &str = "sm.id::text AS id, sm.user_id::text AS user_id, \
    sm.store_id::text AS store_id, sm.role, \
    to_char(sm.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(sm.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

const READ_STORE_FOR_MEMBER_SQL: &str = "SELECT u.is_active, \
    sm.id::text AS membership_id, sm.user_id::text AS membership_user_id, \
    sm.store_id::text AS membership_store_id, sm.role AS membership_role, \
    to_char(sm.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS membership_created_at, \
    to_char(sm.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS membership_updated_at, \
    s.id::text AS store_id, s.name AS store_name, s.category_id AS store_category_id, \
    to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS store_created_at, \
    to_char(s.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS store_updated_at \
    FROM users u \
    LEFT JOIN store_members sm ON sm.user_id = u.id AND sm.store_id = $2::uuid \
    LEFT JOIN stores s ON s.id = sm.store_id \
    WHERE u.id = $1::uuid LIMIT 1";

const READ_ORDER_FOR_MEMBER_SQL: &str = "SELECT u.is_active, \
    sm.id::text AS membership_id, sm.user_id::text AS membership_user_id, \
    sm.store_id::text AS membership_store_id, sm.role AS membership_role, \
    to_char(sm.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS membership_created_at, \
    to_char(sm.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS membership_updated_at, \
    o.id::text AS order_id, o.store_id::text AS order_store_id, o.order_number, \
    o.status AS order_status, o.payment_status AS order_payment_status, \
    o.total_amount AS order_total_amount \
    FROM users u \
    LEFT JOIN store_members sm ON sm.user_id = u.id AND sm.store_id = $2::uuid \
    LEFT JOIN orders o ON o.id = $3::uuid AND o.store_id = $2::uuid AND sm.id IS NOT NULL \
    WHERE u.id = $1::uuid LIMIT 1";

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

fn map_sqlx_error(err: sqlx::Error) -> StoreRepositoryError {
    StoreRepositoryError::Backend(format!(
        "query toko gagal: {}",
        sanitize_detail(&err.to_string())
    ))
}

fn map_store_row(row: &PgRow) -> Result<Store, StoreRepositoryError> {
    let category_id: i16 = row.try_get("category_id").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom category_id toko tidak valid: {err}"))
    })?;
    Ok(Store {
        id: row.try_get("id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom id toko tidak valid: {err}"))
        })?,
        name: row.try_get("name").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom name toko tidak valid: {err}"))
        })?,
        category_id,
        created_at: row.try_get("created_at").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom created_at toko tidak valid: {err}"))
        })?,
        updated_at: row.try_get("updated_at").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom updated_at toko tidak valid: {err}"))
        })?,
    })
}

fn map_membership_row(row: &PgRow) -> Result<StoreMembership, StoreRepositoryError> {
    let role_raw: String = row.try_get("role").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom role keanggotaan tidak valid: {err}"))
    })?;
    let role = StoreRole::parse(&role_raw).ok_or_else(|| {
        StoreRepositoryError::Backend("role keanggotaan toko tidak valid".to_owned())
    })?;
    Ok(StoreMembership {
        id: row.try_get("id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom id keanggotaan tidak valid: {err}"))
        })?,
        user_id: row.try_get("user_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom user_id keanggotaan tidak valid: {err}"))
        })?,
        store_id: row.try_get("store_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom store_id keanggotaan tidak valid: {err}"))
        })?,
        role,
        created_at: row.try_get("created_at").map_err(|err| {
            StoreRepositoryError::Backend(format!(
                "kolom created_at keanggotaan tidak valid: {err}"
            ))
        })?,
        updated_at: row.try_get("updated_at").map_err(|err| {
            StoreRepositoryError::Backend(format!(
                "kolom updated_at keanggotaan tidak valid: {err}"
            ))
        })?,
    })
}

fn map_prefixed_membership(row: &PgRow) -> Result<StoreMembership, StoreRepositoryError> {
    let role_raw: String = row.try_get("membership_role").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom role keanggotaan tidak valid: {err}"))
    })?;
    let role = StoreRole::parse(&role_raw).ok_or_else(|| {
        StoreRepositoryError::Backend("role keanggotaan toko tidak valid".to_owned())
    })?;
    Ok(StoreMembership {
        id: row.try_get("membership_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom id keanggotaan tidak valid: {err}"))
        })?,
        user_id: row.try_get("membership_user_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom user_id keanggotaan tidak valid: {err}"))
        })?,
        store_id: row.try_get("membership_store_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom store_id keanggotaan tidak valid: {err}"))
        })?,
        role,
        created_at: row.try_get("membership_created_at").map_err(|err| {
            StoreRepositoryError::Backend(format!(
                "kolom created_at keanggotaan tidak valid: {err}"
            ))
        })?,
        updated_at: row.try_get("membership_updated_at").map_err(|err| {
            StoreRepositoryError::Backend(format!(
                "kolom updated_at keanggotaan tidak valid: {err}"
            ))
        })?,
    })
}

fn has_membership(row: &PgRow) -> Result<bool, StoreRepositoryError> {
    let membership_id: Option<String> = row.try_get("membership_id").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom id keanggotaan tidak valid: {err}"))
    })?;
    Ok(membership_id.is_some())
}

fn map_read_row(row: &PgRow) -> Result<StoreReadOutcome, StoreRepositoryError> {
    let is_active: bool = row.try_get("is_active").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom is_active pengguna tidak valid: {err}"))
    })?;
    if !is_active {
        return Ok(StoreReadOutcome::InactiveUser);
    }
    if !has_membership(row)? {
        return Ok(StoreReadOutcome::NotMember);
    }
    let membership = map_prefixed_membership(row)?;

    let store_id: Option<String> = row.try_get("store_id").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom id toko tidak valid: {err}"))
    })?;
    let Some(store_id) = store_id else {
        return Ok(StoreReadOutcome::StoreMissing);
    };
    let store = Store {
        id: store_id,
        name: row.try_get("store_name").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom name toko tidak valid: {err}"))
        })?,
        category_id: row.try_get("store_category_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom category_id toko tidak valid: {err}"))
        })?,
        created_at: row.try_get("store_created_at").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom created_at toko tidak valid: {err}"))
        })?,
        updated_at: row.try_get("store_updated_at").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom updated_at toko tidak valid: {err}"))
        })?,
    };

    Ok(StoreReadOutcome::Found {
        store: Box::new(store),
        membership: Box::new(membership),
    })
}

fn map_order_row(row: &PgRow) -> Result<StoreOrderReadOutcome, StoreRepositoryError> {
    let is_active: bool = row.try_get("is_active").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom is_active pengguna tidak valid: {err}"))
    })?;
    if !is_active {
        return Ok(StoreOrderReadOutcome::InactiveUser);
    }
    if !has_membership(row)? {
        return Ok(StoreOrderReadOutcome::NotMember);
    }
    let membership = map_prefixed_membership(row)?;

    let order_id: Option<String> = row.try_get("order_id").map_err(|err| {
        StoreRepositoryError::Backend(format!("kolom id pesanan tidak valid: {err}"))
    })?;
    let Some(order_id) = order_id else {
        return Ok(StoreOrderReadOutcome::OrderMissing);
    };
    let order = StoreOrder {
        id: order_id,
        store_id: row.try_get("order_store_id").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom store_id pesanan tidak valid: {err}"))
        })?,
        order_number: row.try_get("order_number").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom order_number pesanan tidak valid: {err}"))
        })?,
        status: row.try_get("order_status").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom status pesanan tidak valid: {err}"))
        })?,
        payment_status: row.try_get("order_payment_status").map_err(|err| {
            StoreRepositoryError::Backend(format!(
                "kolom payment_status pesanan tidak valid: {err}"
            ))
        })?,
        total_amount: row.try_get("order_total_amount").map_err(|err| {
            StoreRepositoryError::Backend(format!("kolom total_amount pesanan tidak valid: {err}"))
        })?,
    };

    Ok(StoreOrderReadOutcome::Found {
        order: Box::new(order),
        membership: Box::new(membership),
    })
}

pub struct PostgresStoreAccessRepository {
    pool: Arc<SqlxPool>,
}

impl PostgresStoreAccessRepository {
    pub fn new(pool: Arc<SqlxPool>) -> Self {
        Self { pool }
    }

    fn pool(&self) -> &sqlx::PgPool {
        self.pool.pool()
    }
}

impl StoreAccessRepository for PostgresStoreAccessRepository {
    fn get_store_for_member(
        &self,
        user_id: &str,
        store_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreReadOutcome> {
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        Box::pin(async move {
            if !is_uuid(&user_id) || !is_uuid(&store_id) {
                return Ok(StoreReadOutcome::NotMember);
            }
            let row = sqlx::query(READ_STORE_FOR_MEMBER_SQL)
                .bind(&user_id)
                .bind(&store_id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            match row {
                Some(row) => map_read_row(&row),
                None => Ok(StoreReadOutcome::InactiveUser),
            }
        })
    }

    fn update_store_name_for_roles(
        &self,
        user_id: &str,
        store_id: &str,
        name: &str,
        allowed_roles: &'static [StoreRole],
    ) -> StoreRepositoryFuture<'_, StoreUpdateOutcome> {
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        let name = name.to_owned();
        Box::pin(async move {
            if !is_uuid(&user_id) || !is_uuid(&store_id) {
                return Ok(StoreUpdateOutcome::NotMember);
            }

            let mut tx = self.pool().begin().await.map_err(map_sqlx_error)?;

            // Lock order tetap: users (FOR SHARE) -> store_members (FOR UPDATE)
            // -> stores (UPDATE). Deaktivasi akun dan perubahan membership
            // harus menunggu transaksi ini selesai, atau sebaliknya.
            let is_active: Option<bool> =
                sqlx::query_scalar("SELECT is_active FROM users WHERE id = $1::uuid FOR SHARE")
                    .bind(&user_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(map_sqlx_error)?;
            if is_active != Some(true) {
                return Ok(StoreUpdateOutcome::InactiveUser);
            }

            let membership_sql = format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM store_members sm \
                 WHERE sm.user_id = $1::uuid AND sm.store_id = $2::uuid FOR UPDATE"
            );
            let row = sqlx::query(&membership_sql)
                .bind(&user_id)
                .bind(&store_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
            let Some(row) = row else {
                return Ok(StoreUpdateOutcome::NotMember);
            };
            let membership = map_membership_row(&row)?;
            if !allowed_roles.contains(&membership.role) {
                return Ok(StoreUpdateOutcome::RoleDenied);
            }

            let update_sql = format!(
                "UPDATE stores AS s SET name = $2, updated_at = now() \
                 WHERE s.id = $1::uuid RETURNING {STORE_COLUMNS}"
            );
            let row = sqlx::query(&update_sql)
                .bind(&store_id)
                .bind(&name)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx_error)?;
            let Some(row) = row else {
                return Ok(StoreUpdateOutcome::StoreMissing);
            };
            let store = map_store_row(&row)?;

            tx.commit().await.map_err(map_sqlx_error)?;
            Ok(StoreUpdateOutcome::Updated {
                store: Box::new(store),
                membership: Box::new(membership),
            })
        })
    }

    fn get_order_for_member(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
    ) -> StoreRepositoryFuture<'_, StoreOrderReadOutcome> {
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        let order_id = order_id.to_owned();
        Box::pin(async move {
            if !is_uuid(&user_id) || !is_uuid(&store_id) || !is_uuid(&order_id) {
                return Ok(StoreOrderReadOutcome::OrderMissing);
            }
            let row = sqlx::query(READ_ORDER_FOR_MEMBER_SQL)
                .bind(&user_id)
                .bind(&store_id)
                .bind(&order_id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_sqlx_error)?;
            match row {
                Some(row) => map_order_row(&row),
                None => Ok(StoreOrderReadOutcome::InactiveUser),
            }
        })
    }
}
