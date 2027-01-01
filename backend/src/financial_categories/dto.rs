//! DTO dan validasi FIN-07: kategori finansial toko.

use serde::{Deserialize, Serialize};

use crate::domain::DomainError;

const MAX_CATEGORY_NAME_CHARS: usize = 100;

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

fn normalize_category_name(raw: &str) -> Result<String, DomainError> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 {
        return Err(DomainError::validation_field(
            "name",
            "Nama kategori wajib diisi.",
        ));
    }
    if length > MAX_CATEGORY_NAME_CHARS {
        return Err(DomainError::validation_field(
            "name",
            format!("Nama kategori maksimal {MAX_CATEGORY_NAME_CHARS} karakter."),
        ));
    }
    Ok(name.to_owned())
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListCategoriesParams {
    pub transaction_type: Option<String>,
    pub expense_type: Option<String>,
    pub is_active: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListCategoriesFilter {
    pub transaction_type: Option<TransactionType>,
    pub expense_type: Option<ExpenseType>,
    pub is_active: Option<bool>,
}

impl ListCategoriesParams {
    pub fn validate(self) -> Result<ListCategoriesFilter, DomainError> {
        let transaction_type = self
            .transaction_type
            .map(|raw| {
                TransactionType::parse(&raw).ok_or_else(|| {
                    DomainError::validation_field(
                        "transactionType",
                        "Filter transactionType harus income atau expense.",
                    )
                })
            })
            .transpose()?;
        let expense_type = self
            .expense_type
            .map(|raw| {
                ExpenseType::parse(&raw).ok_or_else(|| {
                    DomainError::validation_field(
                        "expenseType",
                        "Filter expenseType harus fixed atau variable.",
                    )
                })
            })
            .transpose()?;
        let is_active = self
            .is_active
            .map(|raw| match raw.trim() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(DomainError::validation_field(
                    "isActive",
                    "Filter isActive harus true atau false.",
                )),
            })
            .transpose()?;
        if expense_type.is_some() && transaction_type == Some(TransactionType::Income) {
            return Err(DomainError::validation_field(
                "expenseType",
                "Filter expenseType tidak dapat digabung dengan transactionType=income.",
            ));
        }
        // Filter expenseType tanpa transactionType otomatis dibatasi ke expense.
        let transaction_type = match (transaction_type, expense_type) {
            (None, Some(_)) => Some(TransactionType::Expense),
            (value, _) => value,
        };
        Ok(ListCategoriesFilter {
            transaction_type,
            expense_type,
            is_active,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateFinancialCategoryRequest {
    pub name: Option<String>,
    pub transaction_type: Option<String>,
    pub expense_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewFinancialCategory {
    pub name: String,
    pub transaction_type: TransactionType,
    pub expense_type: Option<ExpenseType>,
}

impl CreateFinancialCategoryRequest {
    pub fn into_input(self) -> Result<NewFinancialCategory, DomainError> {
        let name =
            normalize_category_name(self.name.as_deref().ok_or_else(|| {
                DomainError::validation_field("name", "Nama kategori wajib diisi.")
            })?)?;
        let transaction_type = self
            .transaction_type
            .as_deref()
            .and_then(TransactionType::parse)
            .ok_or_else(|| {
                DomainError::validation_field(
                    "transactionType",
                    "transactionType harus income atau expense.",
                )
            })?;
        let expense_type = match transaction_type {
            TransactionType::Income => {
                if self.expense_type.is_some() {
                    return Err(DomainError::validation_field(
                        "expenseType",
                        "Kategori income tidak boleh memiliki expenseType.",
                    ));
                }
                None
            }
            TransactionType::Expense => {
                let raw = self.expense_type.as_deref().ok_or_else(|| {
                    DomainError::validation_field(
                        "expenseType",
                        "Kategori expense wajib memiliki expenseType fixed atau variable.",
                    )
                })?;
                Some(ExpenseType::parse(raw).ok_or_else(|| {
                    DomainError::validation_field(
                        "expenseType",
                        "expenseType harus fixed atau variable.",
                    )
                })?)
            }
        };
        Ok(NewFinancialCategory {
            name,
            transaction_type,
            expense_type,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateFinancialCategoryRequest {
    pub name: Option<String>,
}

impl UpdateFinancialCategoryRequest {
    pub fn into_name(self) -> Result<String, DomainError> {
        let raw = self
            .name
            .as_deref()
            .ok_or_else(|| DomainError::validation_field("name", "Nama kategori wajib diisi."))?;
        normalize_category_name(raw)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinancialCategoryResponse {
    pub id: String,
    pub store_id: String,
    pub name: String,
    pub transaction_type: String,
    pub expense_type: Option<String>,
    pub is_system: bool,
    pub is_active: bool,
    pub is_default: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct ListFinancialCategoriesResponse {
    pub data: Vec<FinancialCategoryResponse>,
}

#[derive(Debug, Serialize)]
pub struct FinancialCategoryEnvelope {
    pub category: FinancialCategoryResponse,
}
