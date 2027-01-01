//! Service aplikasi akun finansial FIN-05.
//!
//! Operasi berjalan dalam satu transaksi PostgreSQL bersama
//! `StoreAuthorizationService::authorize_locked`, memakai pola lock yang sama
//! dengan endpoint finansial lain. Query dan insert selalu dibatasi `store_id`
//! dari path.

use postgres::Row;

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::repository::{is_check_or_foreign_violation, row_bool, row_i64, row_string};
use crate::stores::{StoreAction, StoreAuthorizationService};
use crate::users::validation::is_uuid;

use super::dto::{
    CreateFinancialAccountResponse, FinancialAccountResponse, ListFinancialAccountsResponse,
    NewFinancialAccount,
};

const ACCOUNT_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, name, \
    account_type, opening_balance, \
    to_char(opening_balance_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
        AS opening_balance_at, \
    is_active, is_default, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

pub struct FinancialAccountService {
    pool: PgPool,
}

impl FinancialAccountService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list(
        &self,
        user_id: &str,
        store_id: &str,
        is_active: Option<bool>,
    ) -> Result<ListFinancialAccountsResponse, DomainError> {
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
                StoreAction::ViewFinancialAccounts,
            )?;
            let rows = tx
                .query(
                    &format!(
                        "SELECT {ACCOUNT_COLUMNS}
                         FROM financial_accounts
                         WHERE store_id = $1::text::uuid
                           AND ($2::boolean IS NULL OR is_active = $2::boolean)
                         ORDER BY financial_accounts.created_at ASC,
                                  financial_accounts.id ASC"
                    ),
                    &[&context.store_id, &is_active],
                )
                .map_err(DomainError::from)?;
            let data = rows
                .iter()
                .map(account_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().map_err(DomainError::from)?;
            Ok(ListFinancialAccountsResponse { data })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn create(
        &self,
        user_id: &str,
        store_id: &str,
        input: NewFinancialAccount,
    ) -> Result<CreateFinancialAccountResponse, DomainError> {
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
                StoreAction::CreateFinancialAccount,
            )?;
            let row = tx
                .query_one(
                    &format!(
                        "INSERT INTO financial_accounts
                            (store_id, name, account_type, opening_balance,
                             opening_balance_at, is_active, is_default)
                         VALUES ($1::text::uuid, $2, $3, $4,
                                 COALESCE($5::text::timestamptz, now()), true, false)
                         RETURNING {ACCOUNT_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &input.name,
                        &input.account_type.as_str(),
                        &input.opening_balance,
                        &input.opening_balance_at,
                    ],
                )
                .map_err(map_create_error)?;
            let account = account_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(CreateFinancialAccountResponse { account })
        })
        .await
        .map_err(join_error)?
    }
}

fn account_from_row(row: &Row) -> Result<FinancialAccountResponse, DomainError> {
    Ok(FinancialAccountResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        name: row_string(row, "name")?,
        account_type: row_string(row, "account_type")?,
        opening_balance: row_i64(row, "opening_balance")?,
        opening_balance_at: row_string(row, "opening_balance_at")?,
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
    if matches!(
        err.code(),
        Some(code)
            if *code == postgres::error::SqlState::INVALID_DATETIME_FORMAT
                || *code == postgres::error::SqlState::DATETIME_FIELD_OVERFLOW
    ) {
        return DomainError::validation_field("openingBalanceAt", "Waktu saldo awal tidak valid.");
    }
    if is_check_or_foreign_violation(&err) {
        return DomainError::validation("Data akun finansial tidak memenuhi aturan validasi.");
    }
    DomainError::from(err)
}

fn join_error(err: tokio::task::JoinError) -> DomainError {
    DomainError::internal(format!("tugas database akun finansial gagal: {err}"))
}
