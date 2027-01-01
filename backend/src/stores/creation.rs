//! Pembuatan toko eksplisit untuk runtime Axum (AXUM-10).
//!
//! Toko, membership `owner`, dan default finansial (`Penjualan`/`Other`/`Kas`)
//! dibuat dalam satu transaksi PostgreSQL; kegagalan salah satu langkah
//! me-rollback seluruhnya.

use postgres::Row;

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::finance;
use crate::domain::repository::{row_bool, row_string};
use crate::users::StoreRole;
use crate::users::validation::is_uuid;

use super::model::{Store, StoreContext};
use super::service::StoreAuthorizationService;

pub struct CreateStoreInput {
    pub name: String,
    pub category_id: i16,
}

fn map_store_row(row: &Row) -> Result<Store, DomainError> {
    Ok(Store {
        id: row_string(row, "id")?,
        name: row_string(row, "name")?,
        category_id: row
            .try_get("category_id")
            .map_err(|err| DomainError::internal(format!("kolom category_id toko: {err}")))?,
        created_at: row_string(row, "created_at")?,
        updated_at: row_string(row, "updated_at")?,
    })
}

fn create_store_blocking(
    pool: PgPool,
    user_id: String,
    input: CreateStoreInput,
) -> Result<(Store, StoreContext), DomainError> {
    let name = StoreAuthorizationService::normalize_store_name(&input.name)?;
    if input.category_id <= 0 {
        return Err(DomainError::validation_field(
            "categoryId",
            "Kategori toko tidak valid.",
        ));
    }
    if !is_uuid(&user_id) {
        return Err(DomainError::unauthenticated(
            "Token tidak valid atau sudah berakhir.",
        ));
    }

    let mut pooled = pool.acquire().map_err(DomainError::from)?;
    let client = pooled.client_mut().map_err(DomainError::from)?;
    let mut tx = client.transaction().map_err(DomainError::from)?;

    // Pastikan akun masih aktif pada transaksi yang sama dengan pembuatan toko.
    let user_row = tx
        .query_opt(
            "SELECT is_active FROM users WHERE id = $1::text::uuid FOR SHARE",
            &[&user_id],
        )
        .map_err(DomainError::from)?;
    let Some(user_row) = user_row else {
        return Err(DomainError::unauthenticated(
            "Token tidak valid atau sudah berakhir.",
        ));
    };
    if !row_bool(&user_row, "is_active")? {
        return Err(DomainError::unauthenticated(
            "Token tidak valid atau sudah berakhir.",
        ));
    }

    let category_exists = tx
        .query_opt(
            "SELECT 1 FROM store_categories WHERE id = $1",
            &[&input.category_id],
        )
        .map_err(DomainError::from)?
        .is_some();
    if !category_exists {
        return Err(DomainError::validation_field(
            "categoryId",
            "Kategori toko tidak ditemukan.",
        ));
    }

    let store_row = tx
        .query_one(
            "INSERT INTO stores (name, category_id)
             VALUES ($1, $2)
             RETURNING id::text AS id, name, category_id,
                       to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                       to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at",
            &[&name, &input.category_id],
        )
        .map_err(DomainError::from)?;
    let store = map_store_row(&store_row)?;

    let membership_inserted = tx
        .execute(
            "INSERT INTO store_members (user_id, store_id, role)
             VALUES ($1::text::uuid, $2::text::uuid, 'owner')",
            &[&user_id, &store.id],
        )
        .map_err(DomainError::from)?;
    if membership_inserted != 1 {
        return Err(DomainError::internal("gagal membuat membership owner toko"));
    }

    finance::provision_store_defaults(&mut tx, &store.id)?;

    tx.commit().map_err(DomainError::from)?;
    let context = StoreContext {
        user_id,
        store_id: store.id.clone(),
        role: StoreRole::Owner,
    };
    Ok((store, context))
}

/// Buat toko, membership owner, dan default finansial secara atomik.
pub async fn create_store(
    pool: PgPool,
    user_id: &str,
    input: CreateStoreInput,
) -> Result<(Store, StoreContext), DomainError> {
    let user_id = user_id.to_owned();
    tokio::task::spawn_blocking(move || create_store_blocking(pool, user_id, input))
        .await
        .map_err(|err| DomainError::internal(format!("tugas pembuatan toko gagal: {err}")))?
}
