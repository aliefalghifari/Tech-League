//! Domain finansial: pencatatan pendapatan order dan cash inflow pembayaran.
//!
//! Semua fungsi menerima `GenericClient` agar dapat dipanggil di dalam
//! transaksi yang sama dengan perubahan status order; pemanggil bertanggung
//! jawab memegang batas transaksi (commit/rollback).

use postgres::GenericClient;
use postgres::error::SqlState;

use crate::domain::DomainError;
use crate::domain::repository::{row_bool, row_i64, row_opt_string, row_string};

/// Default finansial yang dibuat bersama toko baru dalam transaksi yang sama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreFinancialDefaults {
    pub income_category_id: String,
    pub fixed_expense_category_id: String,
    pub default_account_id: String,
}

/// Idempotency key deterministik untuk cash inflow pembayaran order.
pub fn order_completion_inflow_key(order_id: &str) -> String {
    format!("order:{order_id}:completion:inflow")
}

/// Buat kategori pendapatan sistem (`Penjualan`), kategori fixed expense
/// sistem (`Other`), dan akun kas default (`Kas`) untuk toko baru.
///
/// Harus dipanggil oleh service pembuatan toko di dalam transaksi yang sama
/// dengan insert `stores`, bukan melalui trigger database.
pub fn provision_store_defaults<C: GenericClient>(
    client: &mut C,
    store_id: &str,
) -> Result<StoreFinancialDefaults, DomainError> {
    let category_row = client
        .query_one(
            "INSERT INTO financial_categories
                (store_id, name, transaction_type, expense_type,
                 is_system, is_active, is_default)
             VALUES ($1::text::uuid, 'Penjualan', 'income', NULL, true, true, true)
             RETURNING id::text AS id",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    let fixed_expense_category_row = client
        .query_one(
            "INSERT INTO financial_categories
                (store_id, name, transaction_type, expense_type,
                 is_system, is_active, is_default)
             VALUES ($1::text::uuid, 'Other', 'expense', 'fixed', true, true, false)
             RETURNING id::text AS id",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    let account_row = client
        .query_one(
            "INSERT INTO financial_accounts
                (store_id, name, account_type, opening_balance, opening_balance_at,
                 is_active, is_default)
             VALUES ($1::text::uuid, 'Kas', 'cash', 0, now(), true, true)
             RETURNING id::text AS id",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    Ok(StoreFinancialDefaults {
        income_category_id: row_string(&category_row, "id")?,
        fixed_expense_category_id: row_string(&fixed_expense_category_row, "id")?,
        default_account_id: row_string(&account_row, "id")?,
    })
}

/// Pastikan aktor adalah pengguna aktif dan anggota toko pada `store_members`.
pub fn ensure_store_member<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    user_id: &str,
) -> Result<(), DomainError> {
    let user_row = client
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

    let membership = client
        .query_opt(
            "SELECT 1 AS present
             FROM store_members
             WHERE user_id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&user_id, &store_id],
        )
        .map_err(DomainError::from)?;
    if membership.is_none() {
        return Err(DomainError::forbidden("Anda bukan anggota toko ini."));
    }
    Ok(())
}

/// Validasi akun pembayaran order: harus ada, aktif, dan milik toko yang sama.
///
/// Dipakai saat create/update order agar pilihan akun tidak pernah menunjuk
/// akun lintas toko atau akun nonaktif; kegagalan tidak mengubah data apa pun.
pub fn validate_order_payment_account<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    account_id: &str,
) -> Result<(), DomainError> {
    let row = client
        .query_opt(
            "SELECT is_active
             FROM financial_accounts
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&account_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::not_found("Akun pembayaran tidak ditemukan."));
    };
    if !row_bool(&row, "is_active")? {
        return Err(DomainError::conflict("Akun pembayaran tidak aktif."));
    }
    Ok(())
}

fn resolve_order_inflow_account<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    selected_account_id: Option<&str>,
) -> Result<String, DomainError> {
    let Some(account_id) = selected_account_id else {
        return default_account(client, store_id);
    };
    let row = client
        .query_opt(
            "SELECT is_active
             FROM financial_accounts
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&account_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::conflict(
            "Akun pembayaran pesanan tidak tersedia pada toko ini.",
        ));
    };
    if !row_bool(&row, "is_active")? {
        return Err(DomainError::conflict(
            "Akun pembayaran pesanan tidak aktif.",
        ));
    }
    Ok(account_id.to_owned())
}

fn default_income_category<C: GenericClient>(
    client: &mut C,
    store_id: &str,
) -> Result<String, DomainError> {
    let rows = client
        .query(
            "SELECT id::text AS id
             FROM financial_categories
             WHERE store_id = $1::text::uuid
               AND transaction_type = 'income'
               AND is_default = true
               AND is_active = true
             FOR SHARE",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    match rows.as_slice() {
        [row] => row_string(row, "id"),
        _ => Err(DomainError::conflict(
            "Kategori pendapatan default toko tidak tersedia atau tidak unik.",
        )),
    }
}

fn default_account<C: GenericClient>(
    client: &mut C,
    store_id: &str,
) -> Result<String, DomainError> {
    let rows = client
        .query(
            "SELECT id::text AS id
             FROM financial_accounts
             WHERE store_id = $1::text::uuid
               AND is_default = true
               AND is_active = true
             FOR SHARE",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    match rows.as_slice() {
        [row] => row_string(row, "id"),
        _ => Err(DomainError::conflict(
            "Akun kas default toko tidak tersedia atau tidak unik.",
        )),
    }
}

fn unique_violation(err: &postgres::Error) -> bool {
    matches!(
        err.code(),
        Some(code) if *code == SqlState::UNIQUE_VIOLATION
    )
}

fn insert_order_inflow<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    actor_id: &str,
    order_id: &str,
    transaction_id: &str,
    account_id: &str,
    amount: i64,
) -> Result<(), DomainError> {
    let idempotency_key = order_completion_inflow_key(order_id);
    let inserted = client
        .query_opt(
            "INSERT INTO financial_cash_movements
                (store_id, transaction_id, account_id, created_by, direction,
                 amount, occurred_at, idempotency_key)
             SELECT $1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                    'inflow', $5, o.paid_at, $6
             FROM orders o
             WHERE o.id = $7::text::uuid
               AND o.store_id = $1::text::uuid
               AND o.paid_at IS NOT NULL
             RETURNING id::text AS id",
            &[
                &store_id,
                &transaction_id,
                &account_id,
                &actor_id,
                &amount,
                &idempotency_key,
                &order_id,
            ],
        )
        .map_err(|err| {
            if unique_violation(&err) {
                DomainError::conflict("Pembayaran pesanan ini sudah tercatat.")
            } else {
                DomainError::from(err)
            }
        })?;
    if inserted.is_none() {
        return Err(DomainError::conflict(
            "Waktu pembayaran pesanan tidak tersedia.",
        ));
    }
    Ok(())
}

/// Catat pendapatan saat order menjadi `completed`; bila sudah dibayar, catat
/// cash inflow pada waktu `paid_at` order.
pub fn record_order_completion<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    actor_id: &str,
    order_id: &str,
    create_inflow: bool,
) -> Result<(), DomainError> {
    ensure_store_member(client, store_id, actor_id)?;

    let order_row = client
        .query_opt(
            "SELECT total_amount, payment_account_id::text AS payment_account_id
             FROM orders
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR SHARE",
            &[&order_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(order_row) = order_row else {
        return Err(DomainError::not_found("Pesanan tidak ditemukan."));
    };
    let total_amount = row_i64(&order_row, "total_amount")?;
    let payment_account_id = row_opt_string(&order_row, "payment_account_id")?;
    if total_amount <= 0 {
        return Err(DomainError::invalid_transition(
            "Pesanan dengan total 0 tidak dapat diselesaikan.",
        ));
    }

    let category_id = default_income_category(client, store_id)?;
    let transaction_row = client
        .query_one(
            "INSERT INTO financial_transactions
                (store_id, category_id, created_by, transaction_type, source_type,
                 order_id, amount, occurred_at)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                     'income', 'order_completion', $4::text::uuid, $5, clock_timestamp())
             RETURNING id::text AS id",
            &[&store_id, &category_id, &actor_id, &order_id, &total_amount],
        )
        .map_err(|err| {
            if unique_violation(&err) {
                DomainError::conflict("Pendapatan pesanan ini sudah tercatat.")
            } else {
                DomainError::from(err)
            }
        })?;
    let transaction_id = row_string(&transaction_row, "id")?;

    if create_inflow {
        let account_id =
            resolve_order_inflow_account(client, store_id, payment_account_id.as_deref())?;
        insert_order_inflow(
            client,
            store_id,
            actor_id,
            order_id,
            &transaction_id,
            &account_id,
            total_amount,
        )?;
    }
    Ok(())
}

/// Catat cash inflow ketika order yang sudah `completed` berubah menjadi `paid`.
pub fn record_order_payment_inflow<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    actor_id: &str,
    order_id: &str,
) -> Result<(), DomainError> {
    ensure_store_member(client, store_id, actor_id)?;

    let transaction_row = client
        .query_opt(
            "SELECT ft.id::text AS id, ft.amount,
                    o.payment_account_id::text AS payment_account_id
             FROM financial_transactions ft
             JOIN orders o ON o.id = ft.order_id AND o.store_id = ft.store_id
             WHERE ft.store_id = $1::text::uuid
               AND ft.order_id = $2::text::uuid
               AND ft.source_type = 'order_completion'
               AND ft.status = 'posted'",
            &[&store_id, &order_id],
        )
        .map_err(DomainError::from)?;
    let Some(transaction_row) = transaction_row else {
        return Err(DomainError::conflict(
            "Transaksi pendapatan pesanan tidak ditemukan.",
        ));
    };
    let transaction_id = row_string(&transaction_row, "id")?;
    let amount = row_i64(&transaction_row, "amount")?;
    let payment_account_id = row_opt_string(&transaction_row, "payment_account_id")?;
    let account_id = resolve_order_inflow_account(client, store_id, payment_account_id.as_deref())?;
    insert_order_inflow(
        client,
        store_id,
        actor_id,
        order_id,
        &transaction_id,
        &account_id,
        amount,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_inflow_key_is_deterministic() {
        let order_id = "00000000-0000-4000-8000-000000000001";
        assert_eq!(
            order_completion_inflow_key(order_id),
            format!("order:{order_id}:completion:inflow")
        );
    }
}
