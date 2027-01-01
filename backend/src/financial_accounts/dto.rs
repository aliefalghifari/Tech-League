//! DTO dan validasi FIN-05: akun finansial toko.

use serde::{Deserialize, Serialize};

use crate::domain::DomainError;
use crate::financial_transactions::dto::is_valid_iso8601_timestamp;

const MAX_ACCOUNT_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountType {
    Cash,
    Bank,
    Ewallet,
}

impl AccountType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cash => "cash",
            Self::Bank => "bank",
            Self::Ewallet => "ewallet",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "cash" => Some(Self::Cash),
            "bank" => Some(Self::Bank),
            "ewallet" => Some(Self::Ewallet),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListAccountsParams {
    pub is_active: Option<String>,
}

impl ListAccountsParams {
    pub fn validate(self) -> Result<Option<bool>, DomainError> {
        self.is_active
            .map(|raw| match raw.trim() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(DomainError::validation_field(
                    "isActive",
                    "Filter isActive harus true atau false.",
                )),
            })
            .transpose()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateFinancialAccountRequest {
    pub name: Option<String>,
    pub account_type: Option<String>,
    pub opening_balance: Option<i64>,
    pub opening_balance_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewFinancialAccount {
    pub name: String,
    pub account_type: AccountType,
    pub opening_balance: i64,
    pub opening_balance_at: Option<String>,
}

impl CreateFinancialAccountRequest {
    pub fn into_input(self) -> Result<NewFinancialAccount, DomainError> {
        let name = self
            .name
            .as_deref()
            .ok_or_else(|| DomainError::validation_field("name", "Nama akun wajib diisi."))?;
        let name = name.trim();
        let length = name.chars().count();
        if length == 0 || length > MAX_ACCOUNT_NAME_CHARS {
            return Err(DomainError::validation_field(
                "name",
                format!("Nama akun harus 1–{MAX_ACCOUNT_NAME_CHARS} karakter."),
            ));
        }
        let account_type = self
            .account_type
            .as_deref()
            .and_then(AccountType::parse)
            .ok_or_else(|| {
                DomainError::validation_field(
                    "accountType",
                    "Jenis akun harus cash, bank, atau ewallet.",
                )
            })?;
        let opening_balance = self.opening_balance.unwrap_or(0);
        if opening_balance < 0 {
            return Err(DomainError::validation_field(
                "openingBalance",
                "Saldo awal tidak boleh negatif.",
            ));
        }
        let opening_balance_at = self
            .opening_balance_at
            .as_deref()
            .map(|raw| {
                let trimmed = raw.trim();
                if !is_valid_iso8601_timestamp(trimmed) {
                    return Err(DomainError::validation_field(
                        "openingBalanceAt",
                        "Waktu saldo awal harus berupa timestamp ISO-8601 yang valid.",
                    ));
                }
                Ok(trimmed.to_owned())
            })
            .transpose()?;
        Ok(NewFinancialAccount {
            name: name.to_owned(),
            account_type,
            opening_balance,
            opening_balance_at,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinancialAccountResponse {
    pub id: String,
    pub store_id: String,
    pub name: String,
    pub account_type: String,
    pub opening_balance: i64,
    pub opening_balance_at: String,
    pub is_active: bool,
    pub is_default: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct ListFinancialAccountsResponse {
    pub data: Vec<FinancialAccountResponse>,
}

#[derive(Debug, Serialize)]
pub struct CreateFinancialAccountResponse {
    pub account: FinancialAccountResponse,
}
