//! DTO dan validasi input FIN-04: transaksi finansial, void, dan koreksi order.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::domain::DomainError;
use crate::domain::fixed_expense::CivilDate;
use crate::users::validation::is_uuid;

const MAX_PAGE: i64 = 100_000;
const MAX_DESCRIPTION_CHARS: usize = 2000;
const MAX_REASON_CHARS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionType {
    Income,
    Expense,
}

impl TransactionType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Income => "income",
            Self::Expense => "expense",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "income" => Some(Self::Income),
            "expense" => Some(Self::Expense),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpenseType {
    Fixed,
    Variable,
}

impl ExpenseType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Variable => "variable",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "fixed" => Some(Self::Fixed),
            "variable" => Some(Self::Variable),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionStatus {
    Posted,
    Void,
}

impl TransactionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Posted => "posted",
            Self::Void => "void",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "posted" => Some(Self::Posted),
            "void" => Some(Self::Void),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListTransactionsInput {
    pub page: i64,
    pub limit: i64,
    pub offset: i64,
    pub transaction_type: Option<String>,
    pub expense_type: Option<String>,
    pub status: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewManualTransaction {
    pub transaction_type: TransactionType,
    pub expense_type: Option<ExpenseType>,
    pub category_id: String,
    pub amount: i64,
    pub description: String,
    pub occurred_at: String,
    pub account_id: String,
}

#[derive(Debug, Clone)]
pub struct OrderItemPriceChange {
    pub order_item_id: String,
    pub unit_price: i64,
}

#[derive(Debug, Clone)]
pub struct CashAdjustmentInput {
    pub amount: i64,
    pub account_id: String,
    pub occurred_at: String,
}

#[derive(Debug, Clone)]
pub struct NewOrderCorrection {
    pub reason: String,
    pub expected_updated_at: String,
    pub items: Vec<OrderItemPriceChange>,
    pub cash_adjustment: Option<CashAdjustmentInput>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionResponse {
    pub id: String,
    pub store_id: String,
    pub category_id: String,
    pub created_by: String,
    pub transaction_type: String,
    pub source_type: String,
    pub expense_type: Option<String>,
    pub order_id: Option<String>,
    pub amount: i64,
    pub description: Option<String>,
    pub occurred_at: String,
    pub due_date: Option<String>,
    pub status: String,
    pub voided_at: Option<String>,
    pub voided_by: Option<String>,
    pub void_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CashMovementResponse {
    pub id: String,
    pub store_id: String,
    pub transaction_id: String,
    pub account_id: String,
    pub created_by: String,
    pub direction: String,
    pub amount: i64,
    pub occurred_at: String,
    pub reversal_of_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMeta {
    pub page: i64,
    pub limit: i64,
    pub total: i64,
}

#[derive(Debug, Serialize)]
pub struct ListTransactionsResponse {
    pub data: Vec<TransactionResponse>,
    pub meta: ListMeta,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionDetailResponse {
    pub transaction: TransactionResponse,
    pub cash_movements: Vec<CashMovementResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateManualTransactionResponse {
    pub transaction: TransactionResponse,
    pub cash_movement: CashMovementResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidTransactionResponse {
    pub transaction: TransactionResponse,
    pub reversal_movements: Vec<CashMovementResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderFinancialCorrectionResponse {
    pub order: serde_json::Value,
    pub voided_transaction: TransactionResponse,
    pub replacement_transaction: TransactionResponse,
    pub reversal_movements: Vec<CashMovementResponse>,
    pub correction_movements: Vec<CashMovementResponse>,
}

/// Validasi timestamp ISO-8601 dengan komponen tanggal, waktu, dan offset zona.
pub fn is_valid_iso8601_timestamp(raw: &str) -> bool {
    let value = raw.trim();
    let Some((date_part, rest)) = value.split_once('T') else {
        return false;
    };
    if CivilDate::parse(date_part).is_none() {
        return false;
    }
    let bytes = rest.as_bytes();
    if bytes.len() < 9 || bytes[2] != b':' || bytes[5] != b':' {
        return false;
    }
    let parse_two = |start: usize| -> Option<u32> {
        let a = *bytes.get(start)?;
        let b = *bytes.get(start + 1)?;
        if !a.is_ascii_digit() || !b.is_ascii_digit() {
            return None;
        }
        Some(u32::from(a - b'0') * 10 + u32::from(b - b'0'))
    };
    let (Some(hour), Some(minute), Some(second)) = (parse_two(0), parse_two(3), parse_two(6))
    else {
        return false;
    };
    if hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let mut index = 8;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == start || index - start > 9 {
            return false;
        }
    }
    match bytes.get(index) {
        Some(b'Z') | Some(b'z') => index + 1 == bytes.len(),
        Some(b'+') | Some(b'-') => {
            if bytes.len() != index + 6 || bytes[index + 3] != b':' {
                return false;
            }
            let offset_hour = parse_two(index + 1);
            let offset_minute = parse_two(index + 4);
            matches!(
                (offset_hour, offset_minute),
                (Some(h), Some(m)) if h <= 14 && m <= 59 && (h < 14 || m == 0)
            )
        }
        _ => false,
    }
}

fn normalize_uuid_field(raw: &str, field: &str) -> Result<String, DomainError> {
    let candidate = raw.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(
            field,
            "Format ID tidak valid.",
        ));
    }
    Ok(candidate.to_ascii_lowercase())
}

fn parse_date_field(raw: &str, field: &str) -> Result<CivilDate, DomainError> {
    CivilDate::parse(raw.trim()).ok_or_else(|| {
        DomainError::validation_field(
            field,
            "Tanggal harus berupa tanggal valid dengan format YYYY-MM-DD.",
        )
    })
}

fn parse_timestamp_field(raw: &str, field: &str) -> Result<String, DomainError> {
    let trimmed = raw.trim();
    if !is_valid_iso8601_timestamp(trimmed) {
        return Err(DomainError::validation_field(
            field,
            "Waktu harus berupa timestamp ISO-8601 yang valid.",
        ));
    }
    Ok(trimmed.to_owned())
}

fn normalize_reason(raw: Option<&str>, field: &str) -> Result<String, DomainError> {
    let Some(raw) = raw else {
        return Err(DomainError::validation_field(field, "Alasan wajib diisi."));
    };
    let trimmed = raw.trim();
    let length = trimmed.chars().count();
    if length == 0 || length > MAX_REASON_CHARS {
        return Err(DomainError::validation_field(
            field,
            format!("Alasan harus 1–{MAX_REASON_CHARS} karakter."),
        ));
    }
    Ok(trimmed.to_owned())
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListTransactionsParams {
    pub transaction_type: Option<String>,
    pub expense_type: Option<String>,
    pub status: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

impl ListTransactionsParams {
    pub fn validate(self) -> Result<ListTransactionsInput, DomainError> {
        let transaction_type = self
            .transaction_type
            .map(|raw| {
                TransactionType::parse(&raw)
                    .map(|value| value.as_str().to_owned())
                    .ok_or_else(|| {
                        DomainError::validation_field(
                            "transactionType",
                            "Tipe transaksi harus income atau expense.",
                        )
                    })
            })
            .transpose()?;
        let expense_type = self
            .expense_type
            .map(|raw| {
                ExpenseType::parse(&raw)
                    .map(|value| value.as_str().to_owned())
                    .ok_or_else(|| {
                        DomainError::validation_field(
                            "expenseType",
                            "Klasifikasi pengeluaran harus fixed atau variable.",
                        )
                    })
            })
            .transpose()?;
        let status = self
            .status
            .map(|raw| {
                TransactionStatus::parse(&raw)
                    .map(|value| value.as_str().to_owned())
                    .ok_or_else(|| {
                        DomainError::validation_field(
                            "status",
                            "Status transaksi harus posted atau void.",
                        )
                    })
            })
            .transpose()?;
        let from = self
            .from
            .as_deref()
            .map(|raw| parse_date_field(raw, "from"))
            .transpose()?;
        let to = self
            .to
            .as_deref()
            .map(|raw| parse_date_field(raw, "to"))
            .transpose()?;
        if let (Some(from), Some(to)) = (from, to)
            && from > to
        {
            return Err(DomainError::validation_field(
                "from",
                "Tanggal awal tidak boleh setelah tanggal akhir.",
            ));
        }
        let page = self.page.unwrap_or(1);
        if !(1..=MAX_PAGE).contains(&page) {
            return Err(DomainError::validation_field(
                "page",
                format!("page harus di antara 1 dan {MAX_PAGE}."),
            ));
        }
        let limit = self.limit.unwrap_or(20);
        if !(1..=100).contains(&limit) {
            return Err(DomainError::validation_field(
                "limit",
                "limit harus di antara 1 dan 100.",
            ));
        }
        let offset = (page - 1)
            .checked_mul(limit)
            .ok_or_else(|| DomainError::validation_field("page", "Nilai page terlalu besar."))?;
        Ok(ListTransactionsInput {
            page,
            limit,
            offset,
            transaction_type,
            expense_type,
            status,
            from: from.map(|date| date.to_string()),
            to: to.map(|date| date.to_string()),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateManualTransactionRequest {
    pub transaction_type: Option<String>,
    pub expense_type: Option<String>,
    pub category_id: Option<String>,
    pub amount: Option<i64>,
    pub description: Option<String>,
    pub occurred_at: Option<String>,
    pub account_id: Option<String>,
}

impl CreateManualTransactionRequest {
    pub fn into_input(self) -> Result<NewManualTransaction, DomainError> {
        let transaction_type = self
            .transaction_type
            .as_deref()
            .and_then(TransactionType::parse)
            .ok_or_else(|| {
                DomainError::validation_field(
                    "transactionType",
                    "Tipe transaksi harus income atau expense.",
                )
            })?;
        let expense_type = match transaction_type {
            TransactionType::Income => {
                if self.expense_type.is_some() {
                    return Err(DomainError::validation_field(
                        "expenseType",
                        "Transaksi income tidak menerima expenseType.",
                    ));
                }
                None
            }
            TransactionType::Expense => {
                let parsed = self
                    .expense_type
                    .as_deref()
                    .and_then(ExpenseType::parse)
                    .ok_or_else(|| {
                        DomainError::validation_field(
                            "expenseType",
                            "Pengeluaran manual wajib memakai expenseType variable.",
                        )
                    })?;
                if parsed != ExpenseType::Variable {
                    return Err(DomainError::validation_field(
                        "expenseType",
                        "Pengeluaran tetap wajib dicatat melalui konfirmasi reminder.",
                    ));
                }
                Some(parsed)
            }
        };
        let category_id = normalize_uuid_field(
            self.category_id.as_deref().ok_or_else(|| {
                DomainError::validation_field("categoryId", "Kategori wajib diisi.")
            })?,
            "categoryId",
        )?;
        let amount = self
            .amount
            .ok_or_else(|| DomainError::validation_field("amount", "Nominal wajib diisi."))?;
        if amount <= 0 {
            return Err(DomainError::validation_field(
                "amount",
                "Nominal harus lebih dari 0.",
            ));
        }
        let description = self.description.as_deref().ok_or_else(|| {
            DomainError::validation_field("description", "Deskripsi wajib diisi.")
        })?;
        let description = description.trim();
        let description_length = description.chars().count();
        if description_length == 0 || description_length > MAX_DESCRIPTION_CHARS {
            return Err(DomainError::validation_field(
                "description",
                format!("Deskripsi harus 1–{MAX_DESCRIPTION_CHARS} karakter."),
            ));
        }
        let occurred_at = parse_timestamp_field(
            self.occurred_at.as_deref().ok_or_else(|| {
                DomainError::validation_field("occurredAt", "Waktu transaksi wajib diisi.")
            })?,
            "occurredAt",
        )?;
        let account_id = normalize_uuid_field(
            self.account_id.as_deref().ok_or_else(|| {
                DomainError::validation_field("accountId", "Akun keuangan wajib diisi.")
            })?,
            "accountId",
        )?;
        Ok(NewManualTransaction {
            transaction_type,
            expense_type,
            category_id,
            amount,
            description: description.to_owned(),
            occurred_at,
            account_id,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoidTransactionRequest {
    pub reason: Option<String>,
}

impl VoidTransactionRequest {
    pub fn into_reason(self) -> Result<String, DomainError> {
        normalize_reason(self.reason.as_deref(), "reason")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderCorrectionItemRequest {
    pub order_item_id: Option<String>,
    pub unit_price: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CashAdjustmentRequest {
    pub amount: Option<i64>,
    pub account_id: Option<String>,
    pub occurred_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderFinancialCorrectionRequest {
    pub reason: Option<String>,
    pub expected_updated_at: Option<String>,
    pub items: Option<Vec<OrderCorrectionItemRequest>>,
    pub cash_adjustment: Option<CashAdjustmentRequest>,
}

impl OrderFinancialCorrectionRequest {
    pub fn into_input(self) -> Result<NewOrderCorrection, DomainError> {
        let reason = normalize_reason(self.reason.as_deref(), "reason")?;
        let expected_updated_at = parse_timestamp_field(
            self.expected_updated_at.as_deref().ok_or_else(|| {
                DomainError::validation_field(
                    "expectedUpdatedAt",
                    "Waktu versi pesanan wajib diisi.",
                )
            })?,
            "expectedUpdatedAt",
        )?;
        let raw_items = self.items.ok_or_else(|| {
            DomainError::validation_field("items", "Item yang dikoreksi wajib diisi.")
        })?;
        if raw_items.is_empty() || raw_items.len() > 100 {
            return Err(DomainError::validation_field(
                "items",
                "Item koreksi harus 1–100 baris.",
            ));
        }
        let mut seen = HashSet::with_capacity(raw_items.len());
        let mut items = Vec::with_capacity(raw_items.len());
        for item in raw_items {
            let order_item_id = normalize_uuid_field(
                item.order_item_id.as_deref().ok_or_else(|| {
                    DomainError::validation_field("items", "ID item pesanan wajib diisi.")
                })?,
                "items",
            )?;
            if !seen.insert(order_item_id.clone()) {
                return Err(DomainError::validation_field(
                    "items",
                    "Item pesanan tidak boleh duplikat.",
                ));
            }
            let unit_price = item.unit_price.ok_or_else(|| {
                DomainError::validation_field("items", "Harga satuan wajib diisi.")
            })?;
            if unit_price < 0 {
                return Err(DomainError::validation_field(
                    "items",
                    "Harga satuan tidak boleh negatif.",
                ));
            }
            items.push(OrderItemPriceChange {
                order_item_id,
                unit_price,
            });
        }
        let cash_adjustment = self
            .cash_adjustment
            .map(|adjustment| -> Result<CashAdjustmentInput, DomainError> {
                let amount = adjustment.amount.ok_or_else(|| {
                    DomainError::validation_field(
                        "cashAdjustment",
                        "Nominal cash adjustment wajib diisi.",
                    )
                })?;
                if amount <= 0 {
                    return Err(DomainError::validation_field(
                        "cashAdjustment",
                        "Nominal cash adjustment harus lebih dari 0.",
                    ));
                }
                let account_id = normalize_uuid_field(
                    adjustment.account_id.as_deref().ok_or_else(|| {
                        DomainError::validation_field(
                            "cashAdjustment",
                            "Akun cash adjustment wajib diisi.",
                        )
                    })?,
                    "cashAdjustment",
                )?;
                let occurred_at = parse_timestamp_field(
                    adjustment.occurred_at.as_deref().ok_or_else(|| {
                        DomainError::validation_field(
                            "cashAdjustment",
                            "Waktu cash adjustment wajib diisi.",
                        )
                    })?,
                    "cashAdjustment",
                )?;
                Ok(CashAdjustmentInput {
                    amount,
                    account_id,
                    occurred_at,
                })
            })
            .transpose()?;
        Ok(NewOrderCorrection {
            reason,
            expected_updated_at,
            items,
            cash_adjustment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_iso8601_timestamps() {
        assert!(is_valid_iso8601_timestamp("2026-12-31T10:00:00Z"));
        assert!(is_valid_iso8601_timestamp("2026-12-31T10:00:00.123456Z"));
        assert!(is_valid_iso8601_timestamp("2026-12-31T10:00:00+07:00"));
        assert!(!is_valid_iso8601_timestamp("2026-02-30T10:00:00Z"));
        assert!(!is_valid_iso8601_timestamp("2026-12-31 10:00:00Z"));
        assert!(!is_valid_iso8601_timestamp("2026-12-31T10:00:00"));
        assert!(!is_valid_iso8601_timestamp("2026-12-31T25:00:00Z"));
        assert!(!is_valid_iso8601_timestamp("2026-12-31T10:00:00+15:00"));
    }

    #[test]
    fn manual_request_rejects_fixed_expense_and_income_expense_type() {
        let fixed = CreateManualTransactionRequest {
            transaction_type: Some("expense".to_owned()),
            expense_type: Some("fixed".to_owned()),
            category_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
            amount: Some(1000),
            description: Some("Sewa".to_owned()),
            occurred_at: Some("2026-12-31T10:00:00Z".to_owned()),
            account_id: Some("00000000-0000-4000-8000-000000000002".to_owned()),
        };
        assert!(matches!(
            fixed.into_input(),
            Err(DomainError::Validation { .. })
        ));

        let income_with_expense = CreateManualTransactionRequest {
            transaction_type: Some("income".to_owned()),
            expense_type: Some("variable".to_owned()),
            category_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
            amount: Some(1000),
            description: Some("Penjualan".to_owned()),
            occurred_at: Some("2026-12-31T10:00:00Z".to_owned()),
            account_id: Some("00000000-0000-4000-8000-000000000002".to_owned()),
        };
        assert!(matches!(
            income_with_expense.into_input(),
            Err(DomainError::Validation { .. })
        ));
    }

    #[test]
    fn validates_list_filters_and_pagination() {
        let valid = ListTransactionsParams {
            transaction_type: Some("expense".to_owned()),
            expense_type: Some("variable".to_owned()),
            status: Some("posted".to_owned()),
            from: Some("2026-12-01".to_owned()),
            to: Some("2026-12-31".to_owned()),
            page: Some(2),
            limit: Some(50),
        }
        .validate()
        .expect("filter valid");
        assert_eq!(valid.offset, 50);
        let reversed = ListTransactionsParams {
            from: Some("2026-12-31".to_owned()),
            to: Some("2026-12-01".to_owned()),
            ..Default::default()
        };
        assert!(reversed.validate().is_err());
        let bad_status = ListTransactionsParams {
            status: Some("draft".to_owned()),
            ..Default::default()
        };
        assert!(bad_status.validate().is_err());
    }

    #[test]
    fn validates_order_correction_request() {
        let request = OrderFinancialCorrectionRequest {
            reason: Some("  Harga salah  ".to_owned()),
            expected_updated_at: Some("2026-12-31T10:00:00.000001Z".to_owned()),
            items: Some(vec![OrderCorrectionItemRequest {
                order_item_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
                unit_price: Some(5000),
            }]),
            cash_adjustment: Some(CashAdjustmentRequest {
                amount: Some(1000),
                account_id: Some("00000000-0000-4000-8000-000000000002".to_owned()),
                occurred_at: Some("2026-12-31T10:00:00Z".to_owned()),
            }),
        };
        let input = request.into_input().expect("koreksi valid");
        assert_eq!(input.reason, "Harga salah");

        let duplicate_items = OrderFinancialCorrectionRequest {
            reason: Some("Harga salah".to_owned()),
            expected_updated_at: Some("2026-12-31T10:00:00Z".to_owned()),
            items: Some(vec![
                OrderCorrectionItemRequest {
                    order_item_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
                    unit_price: Some(5000),
                },
                OrderCorrectionItemRequest {
                    order_item_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
                    unit_price: Some(6000),
                },
            ]),
            cash_adjustment: None,
        };
        assert!(duplicate_items.into_input().is_err());
    }
}
