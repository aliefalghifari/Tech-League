//! Service aplikasi fixed expense FIN-03A.
//!
//! Seluruh operasi berjalan di dalam transaksi PostgreSQL yang sama dengan
//! `StoreAuthorizationService::authorize_locked`, sehingga verifikasi
//! `store_members`, tenant scoping `store_id`, dan mutasi tidak dapat
//! dipisahkan oleh perubahan keanggotaan/role. Tanggal lokal dihitung di SQL
//! memakai timezone IANA pengguna (`AT TIME ZONE $tz`) tanpa mengubah session
//! timezone koneksi pooled.

use std::collections::HashSet;

use postgres::{Row, Transaction};

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::fixed_expense::{CivilDate, Frequency, is_overdue, next_occurrence};
use crate::domain::repository::{
    is_check_or_foreign_violation, is_unique_violation, row_bool, row_i64, row_opt_string,
    row_string,
};
use crate::stores::{StoreAction, StoreAuthorizationService};
use crate::users::validation::is_uuid;

use super::dto::{
    ConfirmPayment, NewTemplate, ReminderListMeta, ReminderListResponse, ReminderResponse,
    ReminderStatus, TemplateListResponse, TemplateResponse, UpdateTemplate,
};

const TEMPLATE_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, name, \
    estimated_amount, expense_category_id::text AS expense_category_id, \
    cycle_start_date::text AS cycle_start_date, frequency, is_active, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

const REMINDER_COLUMNS: &str = "id::text AS id, store_id::text AS store_id, \
    template_id::text AS template_id, due_date::text AS due_date, \
    snapshot_name, snapshot_estimated_amount, \
    snapshot_expense_category_id::text AS snapshot_expense_category_id, \
    status, actual_transaction_id::text AS actual_transaction_id, \
    to_char(confirmed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS confirmed_at, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at";

pub struct FixedExpenseService {
    pool: PgPool,
}

impl FixedExpenseService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list_templates(
        &self,
        user_id: &str,
        store_id: &str,
    ) -> Result<TemplateListResponse, DomainError> {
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
                StoreAction::ViewFixedExpenseTemplates,
            )?;
            let rows = tx
                .query(
                    &format!(
                        "SELECT {TEMPLATE_COLUMNS}
                         FROM fixed_expense_templates
                         WHERE store_id = $1::text::uuid
                         ORDER BY created_at DESC, id DESC"
                    ),
                    &[&context.store_id],
                )
                .map_err(DomainError::from)?;
            let data = rows
                .iter()
                .map(template_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().map_err(DomainError::from)?;
            Ok(TemplateListResponse { data })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn create_template(
        &self,
        user_id: &str,
        store_id: &str,
        input: NewTemplate,
    ) -> Result<TemplateResponse, DomainError> {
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
                StoreAction::ManageFixedExpenseTemplates,
            )?;
            validate_template_category(&mut tx, &context.store_id, &input.expense_category_id)?;
            let cycle_start = input.cycle_start_date.to_string();
            let row = tx
                .query_one(
                    &format!(
                        "INSERT INTO fixed_expense_templates
                            (store_id, name, estimated_amount, expense_category_id,
                             cycle_start_date, frequency)
                         VALUES ($1::text::uuid, $2, $3, $4::text::uuid, $5::text::date, $6)
                         RETURNING {TEMPLATE_COLUMNS}"
                    ),
                    &[
                        &context.store_id,
                        &input.name,
                        &input.estimated_amount,
                        &input.expense_category_id,
                        &cycle_start,
                        &input.frequency.as_str(),
                    ],
                )
                .map_err(map_mutation_error)?;
            let template = template_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(template)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn get_template(
        &self,
        user_id: &str,
        store_id: &str,
        template_id: &str,
    ) -> Result<TemplateResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let template_id = validate_uuid_field(template_id, "templateId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewFixedExpenseTemplates,
            )?;
            let template =
                fetch_template(&mut tx, &context.store_id, &template_id)?.ok_or_else(|| {
                    DomainError::not_found("Template pengeluaran tetap tidak ditemukan.")
                })?;
            tx.commit().map_err(DomainError::from)?;
            Ok(template)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn update_template(
        &self,
        user_id: &str,
        store_id: &str,
        template_id: &str,
        input: UpdateTemplate,
    ) -> Result<TemplateResponse, DomainError> {
        if input.is_empty() {
            return Err(DomainError::validation(
                "Tidak ada field template yang diperbarui.",
            ));
        }
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let template_id = validate_uuid_field(template_id, "templateId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ManageFixedExpenseTemplates,
            )?;
            let existing =
                lock_template(&mut tx, &context.store_id, &template_id)?.ok_or_else(|| {
                    DomainError::not_found("Template pengeluaran tetap tidak ditemukan.")
                })?;
            let name = input.name.unwrap_or(existing.name);
            let estimated_amount = input.estimated_amount.unwrap_or(existing.estimated_amount);
            let cycle_start_date = input.cycle_start_date.unwrap_or(existing.cycle_start_date);
            let frequency = input.frequency.unwrap_or(existing.frequency);
            let cycle_start = cycle_start_date.to_string();
            let row = if let Some(category_id) = input.expense_category_id {
                validate_template_category(&mut tx, &context.store_id, &category_id)?;
                tx.query_one(
                    &format!(
                        "UPDATE fixed_expense_templates
                         SET name = $3, estimated_amount = $4,
                             expense_category_id = $5::text::uuid,
                             cycle_start_date = $6::text::date, frequency = $7
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                         RETURNING {TEMPLATE_COLUMNS}"
                    ),
                    &[
                        &template_id,
                        &context.store_id,
                        &name,
                        &estimated_amount,
                        &category_id,
                        &cycle_start,
                        &frequency.as_str(),
                    ],
                )
            } else {
                tx.query_one(
                    &format!(
                        "UPDATE fixed_expense_templates
                         SET name = $3, estimated_amount = $4,
                             cycle_start_date = $5::text::date, frequency = $6
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                         RETURNING {TEMPLATE_COLUMNS}"
                    ),
                    &[
                        &template_id,
                        &context.store_id,
                        &name,
                        &estimated_amount,
                        &cycle_start,
                        &frequency.as_str(),
                    ],
                )
            }
            .map_err(map_mutation_error)?;
            let template = template_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(template)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn set_template_active(
        &self,
        user_id: &str,
        store_id: &str,
        template_id: &str,
        active: bool,
    ) -> Result<TemplateResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let template_id = validate_uuid_field(template_id, "templateId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ManageFixedExpenseTemplates,
            )?;
            let row = tx
                .query_opt(
                    &format!(
                        "UPDATE fixed_expense_templates
                         SET is_active = $3
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                         RETURNING {TEMPLATE_COLUMNS}"
                    ),
                    &[&template_id, &context.store_id, &active],
                )
                .map_err(map_mutation_error)?
                .ok_or_else(|| {
                    DomainError::not_found("Template pengeluaran tetap tidak ditemukan.")
                })?;
            let template = template_from_row(&row)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(template)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn list_reminders(
        &self,
        user_id: &str,
        timezone: &str,
        store_id: &str,
        status: Option<ReminderStatus>,
    ) -> Result<ReminderListResponse, DomainError> {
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
                StoreAction::ViewFixedExpenseReminders,
            )?;
            let today = local_today(&mut tx, &timezone)?;
            generate_and_refresh_reminders(&mut tx, &context.store_id, today)?;
            let status_param = status.map(ReminderStatus::as_str);
            let rows = tx
                .query(
                    &format!(
                        "SELECT {REMINDER_COLUMNS}
                         FROM fixed_expense_reminders
                         WHERE store_id = $1::text::uuid
                           AND ($2::text IS NULL OR status = $2::text)
                         ORDER BY due_date ASC, created_at ASC, id ASC"
                    ),
                    &[&context.store_id, &status_param],
                )
                .map_err(DomainError::from)?;
            let data = rows
                .iter()
                .map(reminder_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit().map_err(DomainError::from)?;
            let total = data.len();
            Ok(ReminderListResponse {
                data,
                meta: ReminderListMeta {
                    total,
                    today: today.to_string(),
                    timezone,
                },
            })
        })
        .await
        .map_err(join_error)?
    }

    pub async fn get_reminder(
        &self,
        user_id: &str,
        timezone: &str,
        store_id: &str,
        reminder_id: &str,
    ) -> Result<ReminderResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let timezone = timezone.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let reminder_id = validate_uuid_field(reminder_id, "reminderId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewFixedExpenseReminders,
            )?;
            let today = local_today(&mut tx, &timezone)?;
            generate_and_refresh_reminders(&mut tx, &context.store_id, today)?;
            let reminder =
                fetch_reminder(&mut tx, &context.store_id, &reminder_id)?.ok_or_else(|| {
                    DomainError::not_found("Reminder pengeluaran tetap tidak ditemukan.")
                })?;
            tx.commit().map_err(DomainError::from)?;
            Ok(reminder)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn confirm_reminder(
        &self,
        user_id: &str,
        timezone: &str,
        store_id: &str,
        reminder_id: &str,
        input: ConfirmPayment,
    ) -> Result<ReminderResponse, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let timezone = timezone.to_owned();
        let store_id = validate_uuid_field(store_id, "storeId")?;
        let reminder_id = validate_uuid_field(reminder_id, "reminderId")?;
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ConfirmFixedExpenseReminder,
            )?;
            let today = local_today(&mut tx, &timezone)?;
            generate_and_refresh_reminders(&mut tx, &context.store_id, today)?;

            let reminder_row = tx
                .query_opt(
                    &format!(
                        "SELECT {REMINDER_COLUMNS}
                         FROM fixed_expense_reminders
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                         FOR UPDATE"
                    ),
                    &[&reminder_id, &context.store_id],
                )
                .map_err(DomainError::from)?
                .ok_or_else(|| {
                    DomainError::not_found("Reminder pengeluaran tetap tidak ditemukan.")
                })?;
            let status = row_string(&reminder_row, "status")?;
            if status == "confirmed" {
                return Err(DomainError::conflict("Reminder sudah dikonfirmasi."));
            }
            let category_id = row_string(&reminder_row, "snapshot_expense_category_id")?;
            let due_date = row_string(&reminder_row, "due_date")?;

            validate_reminder_category(&mut tx, &context.store_id, &category_id)?;
            validate_payment_account(&mut tx, &context.store_id, &input.account_id)?;

            let transaction_date = input.transaction_date.to_string();
            let transaction_row = tx
                .query_one(
                    "INSERT INTO financial_transactions
                        (store_id, category_id, created_by, transaction_type, source_type,
                         amount, description, occurred_at, due_date, expense_type)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                             'expense', 'manual', $4, $5,
                             (($6::text::date)::timestamp AT TIME ZONE $7::text),
                             $8::text::date, 'fixed')
                     RETURNING id::text AS id",
                    &[
                        &context.store_id,
                        &category_id,
                        &context.user_id,
                        &input.actual_amount,
                        &input.description,
                        &transaction_date,
                        &timezone,
                        &due_date,
                    ],
                )
                .map_err(map_mutation_error)?;
            let transaction_id = row_string(&transaction_row, "id")?;

            let movement_row = tx
                .query_opt(
                    "INSERT INTO financial_cash_movements
                        (store_id, transaction_id, account_id, created_by,
                         direction, amount, occurred_at)
                     SELECT $1::text::uuid, ft.id, $2::text::uuid, $3::text::uuid,
                            'outflow', $4, ft.occurred_at
                     FROM financial_transactions ft
                     WHERE ft.id = $5::text::uuid AND ft.store_id = $1::text::uuid
                     RETURNING id::text AS id",
                    &[
                        &context.store_id,
                        &input.account_id,
                        &context.user_id,
                        &input.actual_amount,
                        &transaction_id,
                    ],
                )
                .map_err(map_mutation_error)?;
            if movement_row.is_none() {
                return Err(DomainError::internal(
                    "cash movement pengeluaran tetap gagal dibuat",
                ));
            }

            let updated = tx
                .query_opt(
                    &format!(
                        "UPDATE fixed_expense_reminders
                         SET status = 'confirmed',
                             actual_transaction_id = $3::text::uuid,
                             confirmed_at = now()
                         WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                           AND status IN ('pending', 'overdue')
                         RETURNING {REMINDER_COLUMNS}"
                    ),
                    &[&reminder_id, &context.store_id, &transaction_id],
                )
                .map_err(|err| {
                    if is_unique_violation(&err) {
                        DomainError::conflict("Reminder sudah dikonfirmasi.")
                    } else {
                        map_mutation_error(err)
                    }
                })?;
            let Some(updated) = updated else {
                return Err(DomainError::conflict("Reminder sudah dikonfirmasi."));
            };
            let reminder = reminder_from_row(&updated)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(reminder)
        })
        .await
        .map_err(join_error)?
    }
}

fn template_from_row(row: &Row) -> Result<TemplateResponse, DomainError> {
    Ok(TemplateResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        name: row_string(row, "name")?,
        estimated_amount: row_i64(row, "estimated_amount")?,
        expense_category_id: row_string(row, "expense_category_id")?,
        cycle_start_date: row_string(row, "cycle_start_date")?,
        frequency: row_string(row, "frequency")?,
        is_active: row_bool(row, "is_active")?,
        created_at: row_string(row, "created_at")?,
        updated_at: row_string(row, "updated_at")?,
    })
}

fn reminder_from_row(row: &Row) -> Result<ReminderResponse, DomainError> {
    Ok(ReminderResponse {
        id: row_string(row, "id")?,
        store_id: row_string(row, "store_id")?,
        template_id: row_string(row, "template_id")?,
        due_date: row_string(row, "due_date")?,
        snapshot_name: row_string(row, "snapshot_name")?,
        snapshot_estimated_amount: row_i64(row, "snapshot_estimated_amount")?,
        snapshot_expense_category_id: row_string(row, "snapshot_expense_category_id")?,
        status: row_string(row, "status")?,
        actual_transaction_id: row_opt_string(row, "actual_transaction_id")?,
        confirmed_at: row_opt_string(row, "confirmed_at")?,
        created_at: row_string(row, "created_at")?,
        updated_at: row_string(row, "updated_at")?,
    })
}

struct TemplateState {
    name: String,
    estimated_amount: i64,
    cycle_start_date: CivilDate,
    frequency: Frequency,
}

fn lock_template(
    tx: &mut Transaction<'_>,
    store_id: &str,
    template_id: &str,
) -> Result<Option<TemplateState>, DomainError> {
    let Some(row) = tx
        .query_opt(
            &format!(
                "SELECT {TEMPLATE_COLUMNS}
                 FROM fixed_expense_templates
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid
                 FOR UPDATE"
            ),
            &[&template_id, &store_id],
        )
        .map_err(DomainError::from)?
    else {
        return Ok(None);
    };
    let cycle_raw = row_string(&row, "cycle_start_date")?;
    let cycle_start_date = CivilDate::parse(&cycle_raw)
        .ok_or_else(|| DomainError::internal("cycle_start_date template tidak valid"))?;
    let frequency_raw = row_string(&row, "frequency")?;
    let frequency = Frequency::parse(&frequency_raw)
        .ok_or_else(|| DomainError::internal("frequency template tidak valid"))?;
    Ok(Some(TemplateState {
        name: row_string(&row, "name")?,
        estimated_amount: row_i64(&row, "estimated_amount")?,
        cycle_start_date,
        frequency,
    }))
}

fn fetch_template(
    tx: &mut Transaction<'_>,
    store_id: &str,
    template_id: &str,
) -> Result<Option<TemplateResponse>, DomainError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {TEMPLATE_COLUMNS}
                 FROM fixed_expense_templates
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid"
            ),
            &[&template_id, &store_id],
        )
        .map_err(DomainError::from)?;
    row.as_ref().map(template_from_row).transpose()
}

fn fetch_reminder(
    tx: &mut Transaction<'_>,
    store_id: &str,
    reminder_id: &str,
) -> Result<Option<ReminderResponse>, DomainError> {
    let row = tx
        .query_opt(
            &format!(
                "SELECT {REMINDER_COLUMNS}
                 FROM fixed_expense_reminders
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid"
            ),
            &[&reminder_id, &store_id],
        )
        .map_err(DomainError::from)?;
    row.as_ref().map(reminder_from_row).transpose()
}

fn validate_template_category(
    tx: &mut Transaction<'_>,
    store_id: &str,
    category_id: &str,
) -> Result<(), DomainError> {
    let row = tx
        .query_opt(
            "SELECT transaction_type, expense_type, is_active
             FROM financial_categories
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&category_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::validation_field(
            "expenseCategoryId",
            "Kategori pengeluaran tetap tidak ditemukan pada toko ini.",
        ));
    };
    let transaction_type = row_string(&row, "transaction_type")?;
    let expense_type = row_opt_string(&row, "expense_type")?;
    if transaction_type != "expense" || expense_type.as_deref() != Some("fixed") {
        return Err(DomainError::validation_field(
            "expenseCategoryId",
            "Kategori harus bertipe expense dengan klasifikasi fixed.",
        ));
    }
    if !row_bool(&row, "is_active")? {
        return Err(DomainError::validation_field(
            "expenseCategoryId",
            "Kategori pengeluaran tetap tidak aktif.",
        ));
    }
    Ok(())
}

fn validate_reminder_category(
    tx: &mut Transaction<'_>,
    store_id: &str,
    category_id: &str,
) -> Result<(), DomainError> {
    let row = tx
        .query_opt(
            "SELECT transaction_type, expense_type, is_active
             FROM financial_categories
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&category_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::conflict(
            "Kategori pengeluaran tetap tidak lagi valid untuk toko ini.",
        ));
    };
    let transaction_type = row_string(&row, "transaction_type")?;
    let expense_type = row_opt_string(&row, "expense_type")?;
    if transaction_type != "expense"
        || expense_type.as_deref() != Some("fixed")
        || !row_bool(&row, "is_active")?
    {
        return Err(DomainError::conflict(
            "Kategori pengeluaran tetap tidak lagi valid untuk toko ini.",
        ));
    }
    Ok(())
}

fn validate_payment_account(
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
    if !row_bool(&row, "is_active")? {
        return Err(DomainError::validation_field(
            "accountId",
            "Akun keuangan tidak aktif.",
        ));
    }
    Ok(())
}

fn local_today(tx: &mut Transaction<'_>, timezone: &str) -> Result<CivilDate, DomainError> {
    let row = tx
        .query_one(
            "SELECT ((now() AT TIME ZONE $1::text)::date)::text AS today",
            &[&timezone],
        )
        .map_err(DomainError::from)?;
    let raw = row_string(&row, "today")?;
    CivilDate::parse(&raw)
        .ok_or_else(|| DomainError::internal("tanggal lokal pengguna tidak dapat dihitung"))
}

fn generate_and_refresh_reminders(
    tx: &mut Transaction<'_>,
    store_id: &str,
    today: CivilDate,
) -> Result<(), DomainError> {
    let cutoff = today.add_days(7).ok_or_else(|| {
        DomainError::validation_field("cycleStartDate", "Tanggal jatuh tempo terlalu jauh.")
    })?;
    let templates = tx
        .query(
            "SELECT id::text AS id, name, estimated_amount,
                    expense_category_id::text AS expense_category_id,
                    cycle_start_date::text AS cycle_start_date, frequency
             FROM fixed_expense_templates
             WHERE store_id = $1::text::uuid AND is_active = true
             ORDER BY id
             FOR SHARE",
            &[&store_id],
        )
        .map_err(DomainError::from)?;

    for template in &templates {
        let template_id = row_string(template, "id")?;
        let name = row_string(template, "name")?;
        let estimated_amount = row_i64(template, "estimated_amount")?;
        let category_id = row_string(template, "expense_category_id")?;
        let anchor_raw = row_string(template, "cycle_start_date")?;
        let anchor = CivilDate::parse(&anchor_raw)
            .ok_or_else(|| DomainError::internal("cycle_start_date template tidak valid"))?;
        let frequency_raw = row_string(template, "frequency")?;
        let frequency = Frequency::parse(&frequency_raw)
            .ok_or_else(|| DomainError::internal("frequency template tidak valid"))?;

        let existing_rows = tx
            .query(
                "SELECT due_date::text AS due_date
                 FROM fixed_expense_reminders
                 WHERE template_id = $1::text::uuid AND store_id = $2::text::uuid",
                &[&template_id, &store_id],
            )
            .map_err(DomainError::from)?;
        let mut existing = HashSet::with_capacity(existing_rows.len());
        for row in &existing_rows {
            existing.insert(row_string(row, "due_date")?);
        }

        let mut due = anchor;
        while due <= cutoff {
            let due_text = due.to_string();
            if !existing.contains(&due_text) {
                let status = if is_overdue(today, due) {
                    "overdue"
                } else {
                    "pending"
                };
                tx.execute(
                    "INSERT INTO fixed_expense_reminders
                        (template_id, store_id, due_date, snapshot_name,
                         snapshot_estimated_amount, snapshot_expense_category_id, status)
                     VALUES ($1::text::uuid, $2::text::uuid, $3::text::date, $4,
                             $5, $6::text::uuid, $7)
                     ON CONFLICT (template_id, due_date) DO NOTHING",
                    &[
                        &template_id,
                        &store_id,
                        &due_text,
                        &name,
                        &estimated_amount,
                        &category_id,
                        &status,
                    ],
                )
                .map_err(DomainError::from)?;
            }
            let Some(next) = next_occurrence(anchor, due, frequency) else {
                break;
            };
            if next <= due {
                break;
            }
            due = next;
        }
    }

    let today_text = today.to_string();
    tx.execute(
        "UPDATE fixed_expense_reminders
         SET status = CASE
             WHEN due_date < $2::text::date THEN 'overdue'
             ELSE 'pending'
         END
         WHERE store_id = $1::text::uuid
           AND status IN ('pending', 'overdue')
           AND status IS DISTINCT FROM CASE
             WHEN due_date < $2::text::date THEN 'overdue'
             ELSE 'pending'
         END",
        &[&store_id, &today_text],
    )
    .map_err(DomainError::from)?;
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

fn map_mutation_error(err: postgres::Error) -> DomainError {
    if is_unique_violation(&err) {
        return DomainError::conflict("Data pengeluaran tetap sudah ada atau sudah dikonfirmasi.");
    }
    if is_check_or_foreign_violation(&err) {
        return DomainError::validation("Data tidak memenuhi aturan validasi atau relasi toko.");
    }
    DomainError::from(err)
}

fn join_error(err: tokio::task::JoinError) -> DomainError {
    DomainError::internal(format!("tugas database pengeluaran tetap gagal: {err}"))
}
