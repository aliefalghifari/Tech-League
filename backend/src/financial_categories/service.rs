//! Service aplikasi kategori finansial FIN-07.
//!
//! Setiap operasi berjalan dalam satu transaksi PostgreSQL bersama
//! `StoreAuthorizationService::authorize_locked`; seluruh query dan mutasi
//! dibatasi `store_id` dari path. Mutasi mengunci row kategori `FOR UPDATE`
//! setelah authorization dan menolak perubahan kategori sistem.

use postgres::Row;

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::repository::{
    is_check_or_foreign_violation, row_bool, row_opt_string, row_string,
};
use crate::stores::{StoreAction, StoreAuthorizationService};
use crate::users::validation::is_uuid;

use super::dto::{
    ExpenseType, FinancialCategoryEnvelope, FinancialCategoryResponse, ListCategoriesFilter,
    ListFinancialCategoriesResponse, NewFinancialCategory,
};

const CATEGORY_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, name, \
    transaction_type, expense_type, is_system, is_active, is_default, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

pub struct FinancialCategoryService {
    pool: PgPool,
}

impl FinancialCategoryService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list(
        &self,
        user_id: &str,
        store_id: &str,
        filter: ListCategoriesFilter,
    ) -> Result<ListFinancialCategoriesResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let transaction_type = filter
            .transaction_type
            .map(|value| value.as_str().to_owned());
        let expense_type = filter.expense_type.map(|value| value.as_str().to_owned());
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewFinancialCategories,
            )?;
            let rows = tx
                .query(
                    &format!(
                        "SELECT {CATEGORY_COLUMNS}
                         FROM financial_categories
                         WHERE store_id = $1::text::uuid
                           AND ($2::text IS NULL OR transaction_type = $2::text)
                           AND ($3::text IS NULL OR expense_type = $3::text)
                           AND ($4::boolean IS NULL OR is_active = $4::boolean)
                         ORDER BY transaction_type ASC,
                                  expense_type ASC NULLS FIRST,
                                  name ASC,
                                  id ASC"
                    ),
                    &[
                        &context.store_id,
                        &transaction_type,
                        &expense_type,
                        &filter.is_active,
                    ],
                )
                .map_err(DomainError::from)?;
            let data = rows
                .iter()
                .map(category_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().map_err(DomainError::from)?;
            Ok(ListFinancialCategoriesResponse { data })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn create(
        &self,
        user_id: &str,
        store_id: &str,
        input: NewFinancialCategory,
    ) -> Result<FinancialCategoryEnvelope, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ManageFinancialCategories,
            )?;
            let expense_type = input.expense_type.map(ExpenseType::as_str);
            let row = tx
                .query_one(
                    &format!(
                        "INSERT INTO financial_categories
                            (store_id, name, transaction_type, expense_type,
                             is_system, is_active, is_default)
                         VALUES ($1::text::uuid, $2, $3, $4, false, true, false)
                         RETURNING {CATEGORY_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &input.name,
                        &input.transaction_type.as_str(),
                        &expense_type,
                    ],
                )
                .map_err(map_create_error)?;
            let category = category_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(FinancialCategoryEnvelope { category })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn rename(
        &self,
        user_id: &str,
        store_id: &str,
        category_id: &str,
        name: String,
    ) -> Result<FinancialCategoryEnvelope, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let category_id = validate_uuid_field(category_id, "categoryId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ManageFinancialCategories,
            )?;
            let existing = lock_category(&mut tx, &context.store_id, &category_id)?;
            ensure_mutable(&existing)?;
            let row = tx
                .query_one(
                    &format!(
                        "UPDATE financial_categories
                         SET name = $3
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                         RETURNING {CATEGORY_COLUMNS}"
                    ),
                    &[&category_id, &context.store_id, &name],
                )
                .map_err(map_mutation_error)?;
            let category = category_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(FinancialCategoryEnvelope { category })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn set_active(
        &self,
        user_id: &str,
        store_id: &str,
        category_id: &str,
        active: bool,
    ) -> Result<FinancialCategoryEnvelope, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let category_id = validate_uuid_field(category_id, "categoryId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ManageFinancialCategories,
            )?;
            let existing = lock_category(&mut tx, &context.store_id, &category_id)?;
            ensure_mutable(&existing)?;
            // Status yang sudah sama dikembalikan apa adanya (idempotent) tanpa
            // menyentuh `updated_at`.
            let category = if row_bool(&existing, "is_active")? == active {
                category_from_row(&existing)?
            } else {
                let row = tx
                    .query_one(
                        &format!(
                            "UPDATE financial_categories
                             SET is_active = $3
                             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                             RETURNING {CATEGORY_COLUMNS}"
                        ),
                        &[&category_id, &context.store_id, &active],
                    )
                    .map_err(map_mutation_error)?;
                category_from_row(&row)?
            };
            tx.commit().map_err(DomainError::from)?;
            Ok(FinancialCategoryEnvelope { category })
        })
        .await
        .map_err(join_error)?
    }
}

fn lock_category(
    tx: &mut postgres::Transaction<'_>,
    store_id: &str,
    category_id: &str,
) -> Result<Row, DomainError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {CATEGORY_COLUMNS}
                 FROM financial_categories
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                 FOR UPDATE"
            ),
            &[&category_id, &store_id],
        )
        .map_err(DomainError::from)?;
    row.ok_or_else(|| DomainError::not_found("Kategori finansial tidak ditemukan."))
}

fn ensure_mutable(row: &Row) -> Result<(), DomainError> {
    if row_bool(row, "is_system")? {
        return Err(DomainError::conflict(
            "Kategori sistem tidak dapat diubah atau dinonaktifkan.",
        ));
    }
    Ok(())
}

fn category_from_row(row: &Row) -> Result<FinancialCategoryResponse, DomainError> {
    let transaction_type = row_string(row, "transaction_type")?;
    let expense_type = row_opt_string(row, "expense_type")?;
    Ok(FinancialCategoryResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        name: row_string(row, "name")?,
        transaction_type,
        expense_type,
        is_system: row_bool(row, "is_system")?,
        is_active: row_bool(row, "is_active")?,
        is_default: row_bool(row, "is_default")?,
        created_at: row_string(row, "created_at")?,
        updated_at: row_string(row, "updated_at")?,
    })
}

fn validate_uuid_field(raw: &str, field: &str) -> Result<String, DomainError> {
    let candidate = raw.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(
            field,
            "Format ID tidak valid.",
        ));
    }
    Ok(candidate.to_ascii_lowercase())
}

fn map_create_error(err: postgres::Error) -> DomainError {
    if is_check_or_foreign_violation(&err) {
        return DomainError::validation("Data kategori finansial tidak memenuhi aturan validasi.");
    }
    DomainError::from(err)
}

fn map_mutation_error(err: postgres::Error) -> DomainError {
    if is_check_or_foreign_violation(&err) {
        return DomainError::conflict(
            "Aturan integritas kategori finansial menolak perubahan ini.",
        );
    }
    DomainError::from(err)
}

fn join_error(err: tokio::task::JoinError) -> DomainError {
    DomainError::internal(format!("tugas database kategori finansial gagal: {err}"))
}
