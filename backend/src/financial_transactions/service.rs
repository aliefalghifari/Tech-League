//! Service aplikasi transaksi finansial FIN-04.
//!
//! Semua operasi berjalan di dalam satu transaksi PostgreSQL bersama
//! `StoreAuthorizationService::authorize_locked`, memakai lock order yang sama
//! dengan domain order (`users` → `store_members` → resource). Query dan
//! mutasi selalu dibatasi `store_id` dari path.

use std::collections::HashMap;

use postgres::{Row, Transaction};

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::repository::{
    is_check_or_foreign_violation, is_unique_violation, row_i32, row_i64, row_opt_string,
    row_string,
};
use crate::domain::sales::service as sales;
use crate::stores::{StoreAction, StoreAuthorizationService};
use crate::users::validation::is_uuid;

use super::dto::{
    CashMovementResponse, CreateManualTransactionResponse, ExpenseType, ListMeta,
    ListTransactionsInput, ListTransactionsResponse, NewManualTransaction, NewOrderCorrection,
    OrderFinancialCorrectionResponse, TransactionDetailResponse, TransactionResponse,
    TransactionStatus, TransactionType, VoidTransactionResponse,
};

const TRANSACTION_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, \
    category_id::text AS category_id, created_by::text AS created_by, \
    transaction_type, source_type, expense_type, order_id::text AS order_id, amount, \
    description, \
    to_char(occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS occurred_at, \
    due_date::text AS due_date, status, \
    to_char(voided_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS voided_at, \
    voided_by::text AS voided_by, void_reason, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

const MOVEMENT_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, \
    transaction_id::text AS transaction_id, account_id::text AS account_id, \
    created_by::text AS created_by, direction, amount, \
    to_char(occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS occurred_at, \
    reversal_of_id::text AS reversal_of_id, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at";

const MOVEMENT_COLUMNS_M: &str = "m.id::text AS id, m.store_id::text AS store_id, \
    m.transaction_id::text AS transaction_id, m.account_id::text AS account_id, \
    m.created_by::text AS created_by, m.direction, m.amount, \
    to_char(m.occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS occurred_at, \
    m.reversal_of_id::text AS reversal_of_id, \
    to_char(m.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at";

pub struct FinancialTransactionService {
    pool: PgPool,
}

impl FinancialTransactionService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list(
        &self,
        user_id: &str,
        timezone: &str,
        store_id: &str,
        input: ListTransactionsInput,
    ) -> Result<ListTransactionsResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let timezone = timezone.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewFinancialTransactions,
            )?;

            let total = tx
                .query_one(
                    "SELECT count(*)::bigint AS total
                     FROM financial_transactions
                     WHERE store_id = $1::text::uuid
                       AND ($2::text IS NULL OR transaction_type = $2::text)
                       AND ($3::text IS NULL OR expense_type = $3::text)
                       AND ($4::text IS NULL OR status = $4::text)
                       AND ($5::text IS NULL
                            OR occurred_at >= (($5::text::date)::timestamp AT TIME ZONE $7::text))
                       AND ($6::text IS NULL
                            OR occurred_at < ((($6::text::date + 1)::timestamp) AT TIME ZONE $7::text))",
                    &[
                        &context.store_id,
                        &input.transaction_type,
                        &input.expense_type,
                        &input.status,
                        &input.from,
                        &input.to,
                        &timezone,
                    ],
                )
                .map_err(DomainError::from)?;
            let total = row_i64(&total, "total")?;

            let rows = tx
                .query(
                    &format!(
                        "SELECT {TRANSACTION_COLUMNS}
                         FROM financial_transactions
                         WHERE store_id = $1::text::uuid
                           AND ($2::text IS NULL OR transaction_type = $2::text)
                           AND ($3::text IS NULL OR expense_type = $3::text)
                           AND ($4::text IS NULL OR status = $4::text)
                           AND ($5::text IS NULL
                                OR occurred_at >= (($5::text::date)::timestamp AT TIME ZONE $7::text))
                           AND ($6::text IS NULL
                                OR occurred_at < ((($6::text::date + 1)::timestamp) AT TIME ZONE $7::text))
                         ORDER BY occurred_at DESC, id DESC
                         LIMIT $8 OFFSET $9"
                    ),
                    &[
                        &context.store_id,
                        &input.transaction_type,
                        &input.expense_type,
                        &input.status,
                        &input.from,
                        &input.to,
                        &timezone,
                        &input.limit,
                        &input.offset,
                    ],
                )
                .map_err(DomainError::from)?;
            let data = rows
                .iter()
                .map(transaction_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().map_err(DomainError::from)?;
            Ok(ListTransactionsResponse {
                data,
                meta: ListMeta {
                    page: input.page,
                    limit: input.limit,
                    total,
                },
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn detail(
        &self,
        user_id: &str,
        store_id: &str,
        transaction_id: &str,
    ) -> Result<TransactionDetailResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let transaction_id = validate_uuid_field(transaction_id, "transactionId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewFinancialTransactions,
            )?;
            let transaction = fetch_transaction(&mut tx, &context.store_id, &transaction_id)?
                .ok_or_else(|| DomainError::not_found("Transaksi finansial tidak ditemukan."))?;
            let movements =
                fetch_movements_for_transaction(&mut tx, &context.store_id, &transaction_id)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(TransactionDetailResponse {
                transaction,
                cash_movements: movements,
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn create_manual(
        &self,
        user_id: &str,
        store_id: &str,
        input: NewManualTransaction,
    ) -> Result<CreateManualTransactionResponse, DomainError> {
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
                StoreAction::RecordManualFinancialTransaction,
            )?;
            validate_manual_category(&mut tx, &context.store_id, &input)?;
            validate_manual_account(&mut tx, &context.store_id, &input.account_id)?;

            let expense_type = input.expense_type.map(ExpenseType::as_str);
            let transaction_row = tx
                .query_one(
                    &format!(
                        "INSERT INTO financial_transactions
                            (store_id, category_id, created_by, transaction_type, source_type,
                             amount, description, occurred_at, expense_type)
                         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4, 'manual',
                                 $5, $6, $7::text::timestamptz, $8)
                         RETURNING {TRANSACTION_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &input.category_id,
                        &context.user_id,
                        &input.transaction_type.as_str(),
                        &input.amount,
                        &input.description,
                        &input.occurred_at,
                        &expense_type,
                    ],
                )
                .map_err(map_manual_error)?;
            let transaction = transaction_from_row(&transaction_row)?;

            let direction = match input.transaction_type {
                TransactionType::Income => "inflow",
                TransactionType::Expense => "outflow",
            };
            let movement_row = tx
                .query_one(
                    &format!(
                        "INSERT INTO financial_cash_movements
                            (store_id, transaction_id, account_id, created_by,
                             direction, amount, occurred_at)
                         SELECT $1::text::uuid, ft.id, $2::text::uuid, $3::text::uuid,
                                $4, $5, ft.occurred_at
                         FROM financial_transactions ft
                         WHERE ft.id = $6::text::uuid AND ft.store_id = $1::text::uuid
                         RETURNING {MOVEMENT_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &input.account_id,
                        &context.user_id,
                        &direction,
                        &input.amount,
                        &transaction.id,
                    ],
                )
                .map_err(map_manual_error)?;
            let cash_movement = movement_from_row(&movement_row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(CreateManualTransactionResponse {
                transaction,
                cash_movement,
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn void_transaction(
        &self,
        user_id: &str,
        store_id: &str,
        transaction_id: &str,
        reason: String,
    ) -> Result<VoidTransactionResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let transaction_id = validate_uuid_field(transaction_id, "transactionId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::VoidFinancialTransaction,
            )?;
            let transaction =
                lock_transaction(&mut tx, &context.store_id, &transaction_id)?.ok_or_else(|| {
                    DomainError::not_found("Transaksi finansial tidak ditemukan.")
                })?;
            if transaction.status == TransactionStatus::Void.as_str() {
                return Err(DomainError::conflict("Transaksi finansial sudah void."));
            }
            if transaction.source_type == "order_completion" {
                return Err(DomainError::conflict(
                    "Pendapatan pesanan tidak dapat di-void lewat endpoint umum; gunakan koreksi order.",
                ));
            }
            let (voided, reversal_movements) = void_locked_transaction(
                &mut tx,
                &context.store_id,
                &context.user_id,
                &transaction,
                &reason,
            )?;
            tx.commit().map_err(DomainError::from)?;
            Ok(VoidTransactionResponse {
                transaction: voided,
                reversal_movements,
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn correct_order(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
        input: NewOrderCorrection,
    ) -> Result<OrderFinancialCorrectionResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let order_id = validate_uuid_field(order_id, "orderId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::CorrectOrderFinancials,
            )?;

            let order_row = tx
                .query_opt(
                    "SELECT status, payment_status, total_amount,
                            (updated_at = $3::text::timestamptz) AS expected_matches
                     FROM orders
                     WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                     FOR UPDATE",
                    &[&order_id, &context.store_id, &input.expected_updated_at],
                )
                .map_err(map_validation_timestamp)?
                .ok_or_else(|| DomainError::not_found("Pesanan tidak ditemukan."))?;
            let status = row_string(&order_row, "status")?;
            let payment_status = row_string(&order_row, "payment_status")?;
            let old_total = row_i64(&order_row, "total_amount")?;
            let expected_matches: bool = order_row
                .try_get("expected_matches")
                .map_err(|err| DomainError::internal(format!("kolom expected_matches: {err}")))?;
            if status != "completed" {
                return Err(DomainError::conflict(
                    "Hanya pesanan berstatus completed yang dapat dikoreksi.",
                ));
            }
            if payment_status == "refunded" {
                return Err(DomainError::conflict(
                    "Pesanan dengan status pembayaran refunded tidak dapat dikoreksi.",
                ));
            }
            if !expected_matches {
                return Err(DomainError::conflict(
                    "Pesanan sudah berubah; muat ulang data pesanan sebelum mengoreksi.",
                ));
            }

            let income_rows = tx
                .query(
                    &format!(
                        "SELECT {TRANSACTION_COLUMNS}
                         FROM financial_transactions
                         WHERE store_id = $1::text::uuid
                           AND order_id = $2::text::uuid
                           AND source_type = 'order_completion'
                           AND status = 'posted'
                         FOR UPDATE"
                    ),
                    &[&context.store_id, &order_id],
                )
                .map_err(DomainError::from)?;
            if income_rows.len() != 1 {
                return Err(DomainError::conflict(
                    "Pendapatan pesanan berstatus posted tidak ditemukan atau tidak unik.",
                ));
            }
            let old_income = transaction_from_row(&income_rows[0])?;
            if old_income.amount != old_total {
                return Err(DomainError::conflict(
                    "Nominal pendapatan pesanan tidak sesuai dengan total pesanan.",
                ));
            }

            let item_rows = tx
                .query(
                    "SELECT id::text AS id, quantity, unit_price
                     FROM order_items
                     WHERE order_id = $1::text::uuid
                     ORDER BY created_at ASC, id ASC
                     FOR UPDATE",
                    &[&order_id],
                )
                .map_err(DomainError::from)?;
            struct StoredItem {
                id: String,
                quantity: i32,
                old_price: i64,
            }
            let mut stored_items = Vec::with_capacity(item_rows.len());
            for row in &item_rows {
                stored_items.push(StoredItem {
                    id: row_string(row, "id")?,
                    quantity: row_i32(row, "quantity")?,
                    old_price: row_i64(row, "unit_price")?,
                });
            }
            let mut requested = HashMap::with_capacity(input.items.len());
            for change in &input.items {
                if !stored_items
                    .iter()
                    .any(|item| item.id == change.order_item_id)
                {
                    return Err(DomainError::validation_field(
                        "items",
                        "Item pesanan tidak ditemukan pada pesanan ini.",
                    ));
                }
                requested.insert(change.order_item_id.as_str(), change.unit_price);
            }
            let mut changed_items = Vec::new();
            let mut new_total: i64 = 0;
            for item in &stored_items {
                let new_price = requested
                    .get(item.id.as_str())
                    .copied()
                    .unwrap_or(item.old_price);
                let line_total =
                    i64::from(item.quantity)
                        .checked_mul(new_price)
                        .ok_or_else(|| {
                            DomainError::validation_field("items", "Total item terlalu besar.")
                        })?;
                new_total = new_total.checked_add(line_total).ok_or_else(|| {
                    DomainError::validation_field("items", "Total pesanan terlalu besar.")
                })?;
                if new_price != item.old_price {
                    changed_items.push((
                        item.id.as_str(),
                        item.quantity,
                        item.old_price,
                        new_price,
                    ));
                }
            }
            if changed_items.is_empty() {
                return Err(DomainError::validation_field(
                    "items",
                    "Minimal satu harga item harus berubah.",
                ));
            }
            if new_total <= 0 {
                return Err(DomainError::validation_field(
                    "items",
                    "Total pesanan setelah koreksi harus lebih dari 0.",
                ));
            }

            let total_changed = new_total != old_total;
            let mut adjustment_type: Option<&'static str> = None;
            let mut adjustment_amount: i64 = 0;
            let mut adjustment_account: Option<String> = None;
            let mut adjustment_occurred_at: Option<String> = None;
            match payment_status.as_str() {
                "unpaid" => {
                    if input.cash_adjustment.is_some() {
                        return Err(DomainError::validation_field(
                            "cashAdjustment",
                            "Pesanan unpaid tidak memerlukan cash adjustment.",
                        ));
                    }
                }
                "paid" => {
                    if total_changed {
                        let Some(adjustment) = &input.cash_adjustment else {
                            return Err(DomainError::validation_field(
                                "cashAdjustment",
                                "Cash adjustment wajib diisi saat total pesanan berubah.",
                            ));
                        };
                        let difference = if new_total > old_total {
                            new_total - old_total
                        } else {
                            old_total - new_total
                        };
                        if adjustment.amount != difference {
                            return Err(DomainError::validation_field(
                                "cashAdjustment",
                                "Nominal cash adjustment harus sama dengan selisih total pesanan.",
                            ));
                        }
                        validate_correction_account(
                            &mut tx,
                            &context.store_id,
                            &adjustment.account_id,
                        )?;
                        adjustment_type = Some(if new_total < old_total {
                            "refund"
                        } else {
                            "additional_receipt"
                        });
                        adjustment_amount = adjustment.amount;
                        adjustment_account = Some(adjustment.account_id.clone());
                        adjustment_occurred_at = Some(adjustment.occurred_at.clone());
                    } else if input.cash_adjustment.is_some() {
                        return Err(DomainError::validation_field(
                            "cashAdjustment",
                            "Cash adjustment tidak diperlukan karena total pesanan tidak berubah.",
                        ));
                    }
                }
                _ => {
                    return Err(DomainError::conflict(
                        "Status pembayaran pesanan tidak mengizinkan koreksi.",
                    ));
                }
            }

            let original_account = if payment_status == "paid" {
                let originals = tx
                    .query(
                        &format!(
                            "SELECT {MOVEMENT_COLUMNS_M}
                             FROM financial_cash_movements m
                             WHERE m.store_id = $1::text::uuid
                               AND m.transaction_id = $2::text::uuid
                               AND m.reversal_of_id IS NULL
                             ORDER BY m.occurred_at ASC, m.created_at ASC, m.id ASC"
                        ),
                        &[&context.store_id, &old_income.id],
                    )
                    .map_err(DomainError::from)?;
                if originals.len() != 1 {
                    return Err(DomainError::conflict(
                        "Cash movement pendapatan pesanan tidak sesuai untuk dikoreksi.",
                    ));
                }
                Some(row_string(&originals[0], "account_id")?)
            } else {
                None
            };

            for (item_id, quantity, _old_price, new_price) in &changed_items {
                let updated_rows = tx
                    .execute(
                        "UPDATE order_items
                         SET unit_price = $4
                         WHERE id = $1::text::uuid AND order_id = $2::text::uuid
                           AND quantity = $3",
                        &[item_id, &order_id, quantity, new_price],
                    )
                    .map_err(map_financial_mutation_error)?;
                if updated_rows != 1 {
                    return Err(DomainError::internal(
                        "item pesanan berubah saat koreksi disimpan",
                    ));
                }
            }
            tx.execute(
                "UPDATE orders
                 SET total_amount = $3
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid",
                &[&order_id, &context.store_id, &new_total],
            )
            .map_err(map_financial_mutation_error)?;

            let (voided_transaction, reversal_movements) = void_locked_transaction(
                &mut tx,
                &context.store_id,
                &context.user_id,
                &old_income,
                &input.reason,
            )?;

            let replacement_row = tx
                .query_one(
                    &format!(
                        "INSERT INTO financial_transactions
                            (store_id, category_id, created_by, transaction_type, source_type,
                             order_id, amount, description, occurred_at)
                         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                                 'income', 'order_completion', $4::text::uuid, $5, $6,
                                 clock_timestamp())
                         RETURNING {TRANSACTION_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &old_income.category_id,
                        &context.user_id,
                        &order_id,
                        &new_total,
                        &old_income.description,
                    ],
                )
                .map_err(map_financial_mutation_error)?;
            let replacement_transaction = transaction_from_row(&replacement_row)?;

            let correction_id: String = tx
                .query_one(
                    "INSERT INTO order_financial_corrections
                        (store_id, order_id, voided_transaction_id,
                         replacement_transaction_id, reason, old_total_amount,
                         new_total_amount, created_by)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                             $4::text::uuid, $5, $6, $7, $8::text::uuid)
                     RETURNING id::text AS id",
                    &[
                        &context.store_id,
                        &order_id,
                        &voided_transaction.id,
                        &replacement_transaction.id,
                        &input.reason,
                        &old_total,
                        &new_total,
                        &context.user_id,
                    ],
                )
                .map_err(map_financial_mutation_error)?
                .try_get("id")
                .map_err(|err| DomainError::internal(format!("kolom id koreksi: {err}")))?;

            for (item_id, quantity, old_price, new_price) in &changed_items {
                tx.execute(
                    "INSERT INTO order_financial_correction_items
                        (correction_id, store_id, order_id, order_item_id,
                         quantity, old_unit_price, new_unit_price)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                             $4::text::uuid, $5, $6, $7)",
                    &[
                        &correction_id,
                        &context.store_id,
                        &order_id,
                        item_id,
                        quantity,
                        old_price,
                        new_price,
                    ],
                )
                .map_err(map_financial_mutation_error)?;
            }

            if let (Some(adjustment_type), Some(account_id), Some(occurred_at)) = (
                adjustment_type,
                adjustment_account.as_deref(),
                adjustment_occurred_at.as_deref(),
            ) {
                tx.execute(
                    "INSERT INTO order_financial_cash_adjustments
                        (correction_id, store_id, account_id, adjustment_type,
                         amount, occurred_at, created_by)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                             $4, $5, $6::text::timestamptz, $7::text::uuid)",
                    &[
                        &correction_id,
                        &context.store_id,
                        &account_id,
                        &adjustment_type,
                        &adjustment_amount,
                        &occurred_at,
                        &context.user_id,
                    ],
                )
                .map_err(map_financial_mutation_error)?;
            }

            let mut correction_movements = Vec::new();
            if let Some(account_id) = original_account.as_deref() {
                let idempotency_key = format!(
                    "order:{order_id}:completion:{}:inflow",
                    replacement_transaction.id
                );
                let movement_row = tx
                    .query_one(
                        &format!(
                            "INSERT INTO financial_cash_movements
                                (store_id, transaction_id, account_id, created_by,
                                 direction, amount, occurred_at, idempotency_key)
                             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                                     $4::text::uuid, 'inflow', $5, clock_timestamp(), $6)
                             RETURNING {MOVEMENT_COLUMNS}"
                        ),
                        &[
                            &context.store_id,
                            &replacement_transaction.id,
                            &account_id,
                            &context.user_id,
                            &new_total,
                            &idempotency_key,
                        ],
                    )
                    .map_err(map_financial_mutation_error)?;
                correction_movements.push(movement_from_row(&movement_row)?);
            }

            let order = sales::order_detail(&mut tx, &context.store_id, &order_id)?
                .ok_or_else(|| DomainError::internal("pesanan tidak ditemukan setelah koreksi"))?;
            tx.commit().map_err(DomainError::from)?;
            Ok(OrderFinancialCorrectionResponse {
                order,
                voided_transaction,
                replacement_transaction,
                reversal_movements,
                correction_movements,
            })
        })
        .await
        .map_err(join_error)?
    }
}

fn transaction_from_row(row: &Row) -> Result<TransactionResponse, DomainError> {
    Ok(TransactionResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        category_id: row_string(row, "category_id")?,
        created_by: row_string(row, "created_by")?,
        transaction_type: row_string(row, "transaction_type")?,
        source_type: row_string(row, "source_type")?,
        expense_type: row_opt_string(row, "expense_type")?,
        order_id: row_opt_string(row, "order_id")?,
        amount: row_i64(row, "amount")?,
        description: row_opt_string(row, "description")?,
        occurred_at: row_string(row, "occurred_at")?,
        due_date: row_opt_string(row, "due_date")?,
        status: row_string(row, "status")?,
        voided_at: row_opt_string(row, "voided_at")?,
        voided_by: row_opt_string(row, "voided_by")?,
        void_reason: row_opt_string(row, "void_reason")?,
        created_at: row_string(row, "created_at")?,
        updated_at: row_string(row, "updated_at")?,
    })
}

fn movement_from_row(row: &Row) -> Result<CashMovementResponse, DomainError> {
    Ok(CashMovementResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        transaction_id: row_string(row, "transaction_id")?,
        account_id: row_string(row, "account_id")?,
        created_by: row_string(row, "created_by")?,
        direction: row_string(row, "direction")?,
        amount: row_i64(row, "amount")?,
        occurred_at: row_string(row, "occurred_at")?,
        reversal_of_id: row_opt_string(row, "reversal_of_id")?,
        created_at: row_string(row, "created_at")?,
    })
}

fn fetch_transaction(
    tx: &mut Transaction<'_>,
    store_id: &str,
    transaction_id: &str,
) -> Result<Option<TransactionResponse>, DomainError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {TRANSACTION_COLUMNS}
                 FROM financial_transactions
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid"
            ),
            &[&transaction_id, &store_id],
        )
        .map_err(DomainError::from)?;
    row.as_ref().map(transaction_from_row).transpose()
}

fn lock_transaction(
    tx: &mut Transaction<'_>,
    store_id: &str,
    transaction_id: &str,
) -> Result<Option<TransactionResponse>, DomainError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {TRANSACTION_COLUMNS}
                 FROM financial_transactions
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                 FOR UPDATE"
            ),
            &[&transaction_id, &store_id],
        )
        .map_err(DomainError::from)?;
    row.as_ref().map(transaction_from_row).transpose()
}

fn fetch_movements_for_transaction(
    tx: &mut Transaction<'_>,
    store_id: &str,
    transaction_id: &str,
) -> Result<Vec<CashMovementResponse>, DomainError> {
    let rows = tx
        .query(
            &format!(
                "SELECT {MOVEMENT_COLUMNS}
                 FROM financial_cash_movements
                 WHERE store_id = $1::text::uuid AND transaction_id = $2::text::uuid
                 ORDER BY occurred_at ASC, created_at ASC, id ASC"
            ),
            &[&store_id, &transaction_id],
        )
        .map_err(DomainError::from)?;
    rows.iter().map(movement_from_row).collect()
}

/// Void transaksi yang sudah dikunci dan buat reversal untuk movement asal
/// yang belum direversal. Pemanggil memegang transaksi dan lock `FOR UPDATE`.
fn void_locked_transaction(
    tx: &mut Transaction<'_>,
    store_id: &str,
    actor_id: &str,
    transaction: &TransactionResponse,
    reason: &str,
) -> Result<(TransactionResponse, Vec<CashMovementResponse>), DomainError> {
    if transaction.status == TransactionStatus::Void.as_str() {
        return Err(DomainError::conflict("Transaksi finansial sudah void."));
    }
    let originals = tx
        .query(
            &format!(
                "SELECT {MOVEMENT_COLUMNS_M}
                 FROM financial_cash_movements m
                 WHERE m.store_id = $1::text::uuid
                   AND m.transaction_id = $2::text::uuid
                   AND m.reversal_of_id IS NULL
                   AND NOT EXISTS (
                       SELECT 1
                       FROM financial_cash_movements r
                       WHERE r.store_id = m.store_id AND r.reversal_of_id = m.id
                   )
                 ORDER BY m.occurred_at ASC, m.created_at ASC, m.id ASC
                 FOR UPDATE OF m"
            ),
            &[&store_id, &transaction.id],
        )
        .map_err(DomainError::from)?;
    let mut reversals = Vec::with_capacity(originals.len());
    for original in &originals {
        let original_id = row_string(original, "id")?;
        let account_id = row_string(original, "account_id")?;
        let direction = row_string(original, "direction")?;
        let amount = row_i64(original, "amount")?;
        let reversal_direction = if direction == "inflow" {
            "outflow"
        } else {
            "inflow"
        };
        let row = tx
            .query_one(
                &format!(
                    "INSERT INTO financial_cash_movements
                        (store_id, transaction_id, account_id, created_by,
                         direction, amount, occurred_at, reversal_of_id)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                             $4::text::uuid, $5, $6, now(), $7::text::uuid)
                     RETURNING {MOVEMENT_COLUMNS}"
                ),
                &[
                    &store_id,
                    &transaction.id,
                    &account_id,
                    &actor_id,
                    &reversal_direction,
                    &amount,
                    &original_id,
                ],
            )
            .map_err(map_financial_mutation_error)?;
        reversals.push(movement_from_row(&row)?);
    }

    let updated_row = tx
        .query_one(
            &format!(
                "UPDATE financial_transactions
                 SET status = 'void', voided_at = now(), voided_by = $3::text::uuid,
                     void_reason = $4
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                 RETURNING {TRANSACTION_COLUMNS}"
            ),
            &[&transaction.id, &store_id, &actor_id, &reason],
        )
        .map_err(map_financial_mutation_error)?;
    Ok((transaction_from_row(&updated_row)?, reversals))
}

fn validate_manual_category(
    tx: &mut Transaction<'_>,
    store_id: &str,
    input: &NewManualTransaction,
) -> Result<(), DomainError> {
    let row = tx
        .query_opt(
            "SELECT transaction_type, expense_type, is_active
             FROM financial_categories
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&input.category_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::validation_field(
            "categoryId",
            "Kategori tidak ditemukan pada toko ini.",
        ));
    };
    if !row
        .try_get::<_, bool>("is_active")
        .map_err(|err| DomainError::internal(format!("kolom is_active: {err}")))?
    {
        return Err(DomainError::validation_field(
            "categoryId",
            "Kategori tidak aktif.",
        ));
    }
    let category_type = row_string(&row, "transaction_type")?;
    let category_expense_type = row_opt_string(&row, "expense_type")?;
    if category_type != input.transaction_type.as_str() {
        return Err(DomainError::validation_field(
            "categoryId",
            "Tipe kategori tidak sesuai dengan tipe transaksi.",
        ));
    }
    match input.transaction_type {
        TransactionType::Income => {
            if category_expense_type.is_some() {
                return Err(DomainError::validation_field(
                    "categoryId",
                    "Kategori income tidak boleh memiliki expense_type.",
                ));
            }
        }
        TransactionType::Expense => {
            if category_expense_type.as_deref() != Some(ExpenseType::Variable.as_str()) {
                return Err(DomainError::validation_field(
                    "categoryId",
                    "Pengeluaran manual hanya menerima kategori expense bertipe variable.",
                ));
            }
        }
    }
    Ok(())
}

fn validate_manual_account(
    tx: &mut Transaction<'_>,
    store_id: &str,
    account_id: &str,
) -> Result<(), DomainError> {
    let row = tx
        .query_opt(
            "SELECT is_active
             FROM financial_accounts
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&account_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::validation_field(
            "accountId",
            "Akun keuangan tidak ditemukan pada toko ini.",
        ));
    };
    if !row
        .try_get::<_, bool>("is_active")
        .map_err(|err| DomainError::internal(format!("kolom is_active: {err}")))?
    {
        return Err(DomainError::validation_field(
            "accountId",
            "Akun keuangan tidak aktif.",
        ));
    }
    Ok(())
}

fn validate_correction_account(
    tx: &mut Transaction<'_>,
    store_id: &str,
    account_id: &str,
) -> Result<(), DomainError> {
    let row = tx
        .query_opt(
            "SELECT is_active
             FROM financial_accounts
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&account_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::validation_field(
            "cashAdjustment",
            "Akun cash adjustment tidak ditemukan pada toko ini.",
        ));
    };
    if !row
        .try_get::<_, bool>("is_active")
        .map_err(|err| DomainError::internal(format!("kolom is_active: {err}")))?
    {
        return Err(DomainError::validation_field(
            "cashAdjustment",
            "Akun cash adjustment tidak aktif.",
        ));
    }
    Ok(())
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

fn map_manual_error(err: postgres::Error) -> DomainError {
    if is_unique_violation(&err) {
        return DomainError::conflict("Transaksi finansial duplikat.");
    }
    if is_check_or_foreign_violation(&err) {
        return DomainError::validation("Data transaksi finansial tidak memenuhi aturan validasi.");
    }
    DomainError::from(err)
}

fn map_financial_mutation_error(err: postgres::Error) -> DomainError {
    if is_unique_violation(&err) {
        return DomainError::conflict("Keadaan ledger finansial tidak mengizinkan koreksi ini.");
    }
    if is_check_or_foreign_violation(&err) {
        return DomainError::conflict("Aturan integritas finansial menolak perubahan ini.");
    }
    DomainError::from(err)
}

fn map_validation_timestamp(err: postgres::Error) -> DomainError {
    if matches!(
        err.code(),
        Some(code) if *code == postgres::error::SqlState::INVALID_DATETIME_FORMAT
    ) {
        return DomainError::validation_field(
            "expectedUpdatedAt",
            "Waktu versi pesanan tidak valid.",
        );
    }
    DomainError::from(err)
}

fn join_error(err: tokio::task::JoinError) -> DomainError {
    DomainError::internal(format!("tugas database transaksi finansial gagal: {err}"))
}
