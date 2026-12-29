//! DTO request/response FIN-03A (template & reminder pengeluaran tetap).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::domain::DomainError;
use crate::domain::fixed_expense::{CivilDate, Frequency};
use crate::users::validation::is_uuid;

pub const MAX_TEMPLATE_NAME_CHARS: usize = 120;
pub const MAX_DESCRIPTION_CHARS: usize = 2000;

/// Membedakan field PATCH yang tidak dikirim, dikirim `null`, atau berisi nilai.
#[derive(Debug, Default)]
pub enum PatchField<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}

impl<'de, T> Deserialize<'de> for PatchField<T>
where
    T: DeserializeOwned,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Option::<T>::deserialize(deserializer)?;
        Ok(match value {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderStatus {
    Pending,
    Overdue,
    Confirmed,
}

impl ReminderStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Overdue => "overdue",
            Self::Confirmed => "confirmed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "overdue" => Some(Self::Overdue),
            "confirmed" => Some(Self::Confirmed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewTemplate {
    pub name: String,
    pub estimated_amount: i64,
    pub expense_category_id: String,
    pub cycle_start_date: CivilDate,
    pub frequency: Frequency,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateTemplate {
    pub name: Option<String>,
    pub estimated_amount: Option<i64>,
    pub expense_category_id: Option<String>,
    pub cycle_start_date: Option<CivilDate>,
    pub frequency: Option<Frequency>,
}

impl UpdateTemplate {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.estimated_amount.is_none()
            && self.expense_category_id.is_none()
            && self.cycle_start_date.is_none()
            && self.frequency.is_none()
    }
}

#[derive(Debug, Clone)]
pub struct ConfirmPayment {
    pub actual_amount: i64,
    pub transaction_date: CivilDate,
    pub description: String,
    pub account_id: String,
}

fn normalize_template_name(raw: &str) -> Result<String, DomainError> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 {
        return Err(DomainError::validation_field(
            "name",
            "Nama template wajib diisi.",
        ));
    }
    if length > MAX_TEMPLATE_NAME_CHARS {
        return Err(DomainError::validation_field(
            "name",
            format!("Nama template maksimal {MAX_TEMPLATE_NAME_CHARS} karakter."),
        ));
    }
    Ok(name.to_owned())
}

fn validate_positive_amount(amount: i64, field: &str, label: &str) -> Result<i64, DomainError> {
    if amount <= 0 {
        return Err(DomainError::validation_field(
            field,
            format!("{label} harus lebih dari 0."),
        ));
    }
    Ok(amount)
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

fn parse_frequency_field(raw: &str) -> Result<Frequency, DomainError> {
    Frequency::parse(raw.trim()).ok_or_else(|| {
        DomainError::validation_field(
            "frequency",
            "Frekuensi harus salah satu dari weekly, monthly, atau yearly.",
        )
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTemplateRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, rename = "estimatedAmount")]
    pub estimated_amount: Option<i64>,
    #[serde(default, rename = "expenseCategoryId")]
    pub expense_category_id: Option<String>,
    #[serde(default, rename = "cycleStartDate")]
    pub cycle_start_date: Option<String>,
    #[serde(default)]
    pub frequency: Option<String>,
}

impl CreateTemplateRequest {
    pub fn into_input(self) -> Result<NewTemplate, DomainError> {
        let name =
            normalize_template_name(self.name.as_deref().ok_or_else(|| {
                DomainError::validation_field("name", "Nama template wajib diisi.")
            })?)?;
        let estimated_amount = validate_positive_amount(
            self.estimated_amount.ok_or_else(|| {
                DomainError::validation_field("estimatedAmount", "Nominal perkiraan wajib diisi.")
            })?,
            "estimatedAmount",
            "Nominal perkiraan",
        )?;
        let expense_category_id = normalize_uuid_field(
            self.expense_category_id.as_deref().ok_or_else(|| {
                DomainError::validation_field(
                    "expenseCategoryId",
                    "Kategori pengeluaran tetap wajib diisi.",
                )
            })?,
            "expenseCategoryId",
        )?;
        let cycle_start_date = parse_date_field(
            self.cycle_start_date.as_deref().ok_or_else(|| {
                DomainError::validation_field("cycleStartDate", "Tanggal mulai siklus wajib diisi.")
            })?,
            "cycleStartDate",
        )?;
        let frequency = parse_frequency_field(self.frequency.as_deref().ok_or_else(|| {
            DomainError::validation_field("frequency", "Frekuensi wajib diisi.")
        })?)?;
        Ok(NewTemplate {
            name,
            estimated_amount,
            expense_category_id,
            cycle_start_date,
            frequency,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateTemplateRequest {
    #[serde(default)]
    pub name: PatchField<String>,
    #[serde(default, rename = "estimatedAmount")]
    pub estimated_amount: PatchField<i64>,
    #[serde(default, rename = "expenseCategoryId")]
    pub expense_category_id: PatchField<String>,
    #[serde(default, rename = "cycleStartDate")]
    pub cycle_start_date: PatchField<String>,
    #[serde(default)]
    pub frequency: PatchField<String>,
}

fn patch_value<T>(field: PatchField<T>, name: &str, label: &str) -> Result<Option<T>, DomainError> {
    match field {
        PatchField::Missing => Ok(None),
        PatchField::Null => Err(DomainError::validation_field(
            name,
            format!("{label} tidak boleh null."),
        )),
        PatchField::Value(value) => Ok(Some(value)),
    }
}

impl UpdateTemplateRequest {
    pub fn into_update(self) -> Result<UpdateTemplate, DomainError> {
        let name = patch_value(self.name, "name", "Nama template")?
            .map(|value| normalize_template_name(&value))
            .transpose()?;
        let estimated_amount = patch_value(
            self.estimated_amount,
            "estimatedAmount",
            "Nominal perkiraan",
        )?
        .map(|amount| validate_positive_amount(amount, "estimatedAmount", "Nominal perkiraan"))
        .transpose()?;
        let expense_category_id = patch_value(
            self.expense_category_id,
            "expenseCategoryId",
            "Kategori pengeluaran tetap",
        )?
        .map(|value| normalize_uuid_field(&value, "expenseCategoryId"))
        .transpose()?;
        let cycle_start_date = patch_value(
            self.cycle_start_date,
            "cycleStartDate",
            "Tanggal mulai siklus",
        )?
        .map(|value| parse_date_field(&value, "cycleStartDate"))
        .transpose()?;
        let frequency = patch_value(self.frequency, "frequency", "Frekuensi")?
            .map(|value| parse_frequency_field(&value))
            .transpose()?;
        let update = UpdateTemplate {
            name,
            estimated_amount,
            expense_category_id,
            cycle_start_date,
            frequency,
        };
        if update.is_empty() {
            return Err(DomainError::validation(
                "Tidak ada field template yang diperbarui.",
            ));
        }
        Ok(update)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReminderListParams {
    #[serde(default)]
    pub status: Option<String>,
}

impl ReminderListParams {
    pub fn validate(self) -> Result<Option<ReminderStatus>, DomainError> {
        self.status
            .as_deref()
            .map(|raw| {
                let trimmed = raw.trim();
                ReminderStatus::parse(trimmed).ok_or_else(|| {
                    DomainError::validation_field(
                        "status",
                        "Status reminder harus pending, overdue, atau confirmed.",
                    )
                })
            })
            .transpose()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmReminderRequest {
    #[serde(default, rename = "actualAmount")]
    pub actual_amount: Option<i64>,
    #[serde(default, rename = "transactionDate")]
    pub transaction_date: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "accountId")]
    pub account_id: Option<String>,
}

impl ConfirmReminderRequest {
    pub fn into_input(self) -> Result<ConfirmPayment, DomainError> {
        let actual_amount = validate_positive_amount(
            self.actual_amount.ok_or_else(|| {
                DomainError::validation_field("actualAmount", "Nominal aktual wajib diisi.")
            })?,
            "actualAmount",
            "Nominal aktual",
        )?;
        let transaction_date = parse_date_field(
            self.transaction_date.as_deref().ok_or_else(|| {
                DomainError::validation_field("transactionDate", "Tanggal transaksi wajib diisi.")
            })?,
            "transactionDate",
        )?;
        let description = self.description.as_deref().ok_or_else(|| {
            DomainError::validation_field("description", "Deskripsi wajib diisi.")
        })?;
        let description = description.trim();
        if description.is_empty() {
            return Err(DomainError::validation_field(
                "description",
                "Deskripsi wajib diisi.",
            ));
        }
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(DomainError::validation_field(
                "description",
                format!("Deskripsi maksimal {MAX_DESCRIPTION_CHARS} karakter."),
            ));
        }
        let account_id = normalize_uuid_field(
            self.account_id.as_deref().ok_or_else(|| {
                DomainError::validation_field("accountId", "Akun keuangan wajib diisi.")
            })?,
            "accountId",
        )?;
        Ok(ConfirmPayment {
            actual_amount,
            transaction_date,
            description: description.to_owned(),
            account_id,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateResponse {
    pub id: String,
    pub store_id: String,
    pub name: String,
    pub estimated_amount: i64,
    pub expense_category_id: String,
    pub cycle_start_date: String,
    pub frequency: String,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct TemplateListResponse {
    pub data: Vec<TemplateResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderResponse {
    pub id: String,
    pub store_id: String,
    pub template_id: String,
    pub due_date: String,
    pub snapshot_name: String,
    pub snapshot_estimated_amount: i64,
    pub snapshot_expense_category_id: String,
    pub status: String,
    pub actual_transaction_id: Option<String>,
    pub confirmed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderListMeta {
    pub total: usize,
    pub today: String,
    pub timezone: String,
}

#[derive(Debug, Serialize)]
pub struct ReminderListResponse {
    pub data: Vec<ReminderResponse>,
    pub meta: ReminderListMeta,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_create_template_request() {
        let request = CreateTemplateRequest {
            name: Some("  Sewa Toko  ".to_owned()),
            estimated_amount: Some(1_500_000),
            expense_category_id: Some("00000000-0000-4000-8000-000000000010".to_owned()),
            cycle_start_date: Some("2026-01-31".to_owned()),
            frequency: Some("monthly".to_owned()),
        };
        let input = request.into_input().expect("input valid");
        assert_eq!(input.name, "Sewa Toko");
        assert_eq!(input.cycle_start_date.to_string(), "2026-01-31");
        assert_eq!(input.frequency, Frequency::Monthly);

        let invalid_amount = CreateTemplateRequest {
            name: Some("Sewa".to_owned()),
            estimated_amount: Some(0),
            expense_category_id: Some("00000000-0000-4000-8000-000000000010".to_owned()),
            cycle_start_date: Some("2026-01-31".to_owned()),
            frequency: Some("monthly".to_owned()),
        };
        assert!(matches!(
            invalid_amount.into_input(),
            Err(DomainError::Validation { .. })
        ));
    }

    #[test]
    fn validates_confirm_payment_request() {
        let request = ConfirmReminderRequest {
            actual_amount: Some(125_000),
            transaction_date: Some("2026-02-01".to_owned()),
            description: Some("  Bayar sewa Februari  ".to_owned()),
            account_id: Some("00000000-0000-4000-8000-000000000020".to_owned()),
        };
        let input = request.into_input().expect("input valid");
        assert_eq!(input.actual_amount, 125_000);
        assert_eq!(input.description, "Bayar sewa Februari");

        let missing_account = ConfirmReminderRequest {
            actual_amount: Some(1),
            transaction_date: Some("2026-02-01".to_owned()),
            description: Some("Bayar".to_owned()),
            account_id: None,
        };
        assert!(matches!(
            missing_account.into_input(),
            Err(DomainError::Validation { .. })
        ));
    }

    #[test]
    fn update_rejects_null_and_empty_patch() {
        let request = UpdateTemplateRequest {
            name: PatchField::Null,
            estimated_amount: PatchField::Missing,
            expense_category_id: PatchField::Missing,
            cycle_start_date: PatchField::Missing,
            frequency: PatchField::Missing,
        };
        assert!(matches!(
            request.into_update(),
            Err(DomainError::Validation { .. })
        ));
        let empty = UpdateTemplateRequest {
            name: PatchField::Missing,
            estimated_amount: PatchField::Missing,
            expense_category_id: PatchField::Missing,
            cycle_start_date: PatchField::Missing,
            frequency: PatchField::Missing,
        };
        assert!(matches!(
            empty.into_update(),
            Err(DomainError::Validation { .. })
        ));
    }
}
