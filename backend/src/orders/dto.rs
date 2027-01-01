//! DTO request order Axum (nested `storeId`) dan validasi input.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

use crate::domain::DomainError;
use crate::domain::sales::service::{NewOrder, NewOrderItem, UpdateOrder};
use crate::domain::sales::{is_valid_order_status, is_valid_payment_status};
use crate::users::validation::is_uuid;

const MAX_PAGE: i64 = 100_000;
const MAX_ADDRESS_CHARS: usize = 500;
const MAX_NOTES_CHARS: usize = 1000;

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateOrderRequest {
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub customer_address: Option<String>,
    pub notes: Option<String>,
    pub payment_account_id: Option<String>,
    pub items: Option<Vec<CreateOrderItemRequest>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateOrderItemRequest {
    pub product_id: Option<String>,
    pub quantity: Option<i64>,
    pub unit_price: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateOrderRequest {
    #[serde(default)]
    pub status: PatchField<String>,
    #[serde(default)]
    pub payment_status: PatchField<String>,
    #[serde(default)]
    pub notes: PatchField<String>,
    #[serde(default)]
    pub payment_account_id: PatchField<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListOrdersParams {
    pub status: Option<String>,
    pub payment_status: Option<String>,
    pub search: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ListOrdersInput {
    pub page: i64,
    pub limit: i64,
    pub offset: i64,
    pub status: Option<String>,
    pub payment_status: Option<String>,
    pub search: Option<String>,
}

fn limited_text_field(
    raw: &str,
    field: &str,
    label: &str,
    max_chars: usize,
) -> Result<String, DomainError> {
    if raw.chars().count() > max_chars {
        return Err(DomainError::validation_field(
            field,
            format!("{label} maksimal {max_chars} karakter."),
        ));
    }
    Ok(raw.to_owned())
}

fn normalize_uuid_field(
    raw: &str,
    field: &str,
    invalid_message: &str,
) -> Result<String, DomainError> {
    let candidate = raw.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(field, invalid_message));
    }
    Ok(candidate.to_ascii_lowercase())
}

impl CreateOrderRequest {
    pub fn into_new_order(self) -> Result<NewOrder, DomainError> {
        let customer_name = match self.customer_name {
            Some(raw) => {
                let trimmed = raw.trim();
                let length = trimmed.chars().count();
                if !(1..=120).contains(&length) {
                    return Err(DomainError::validation_field(
                        "customerName",
                        "Nama pelanggan harus 1–120 karakter.",
                    ));
                }
                trimmed.to_owned()
            }
            None => {
                return Err(DomainError::validation_field(
                    "customerName",
                    "Nama pelanggan wajib diisi.",
                ));
            }
        };

        let customer_phone = match self.customer_phone {
            Some(raw) => {
                let trimmed = raw.trim();
                let length = trimmed.chars().count();
                if !(5..=30).contains(&length) {
                    return Err(DomainError::validation_field(
                        "customerPhone",
                        "Telepon pelanggan harus 5–30 karakter.",
                    ));
                }
                Some(trimmed.to_owned())
            }
            None => None,
        };

        let customer_address = match self.customer_address {
            Some(raw) => Some(limited_text_field(
                &raw,
                "customerAddress",
                "Alamat pelanggan",
                MAX_ADDRESS_CHARS,
            )?),
            None => None,
        };
        let notes = match self.notes {
            Some(raw) => Some(limited_text_field(
                &raw,
                "notes",
                "Catatan",
                MAX_NOTES_CHARS,
            )?),
            None => None,
        };
        let payment_account_id = match self.payment_account_id {
            Some(raw) => normalize_uuid_field(
                &raw,
                "paymentAccountId",
                "Format ID akun pembayaran tidak valid.",
            )?,
            None => {
                return Err(DomainError::validation_field(
                    "paymentAccountId",
                    "Akun pembayaran wajib diisi.",
                ));
            }
        };

        let raw_items = match self.items {
            Some(items) => items,
            None => {
                return Err(DomainError::validation_field(
                    "items",
                    "Item pesanan wajib diisi.",
                ));
            }
        };
        if raw_items.is_empty() || raw_items.len() > 100 {
            return Err(DomainError::validation_field(
                "items",
                "Item pesanan harus 1–100 baris.",
            ));
        }

        let mut items = Vec::with_capacity(raw_items.len());
        for item in raw_items {
            let product_id = match item.product_id {
                Some(raw) => normalize_uuid_field(&raw, "items", "Format ID tidak valid.")?,
                None => {
                    return Err(DomainError::validation_field(
                        "items",
                        "Produk wajib diisi.",
                    ));
                }
            };
            let quantity_raw = match item.quantity {
                Some(value) => value,
                None => {
                    return Err(DomainError::validation_field(
                        "items",
                        "Jumlah wajib diisi.",
                    ));
                }
            };
            if quantity_raw < 1 || quantity_raw > i64::from(i32::MAX) {
                return Err(DomainError::validation_field(
                    "items",
                    "Jumlah item harus bilangan bulat minimal 1.",
                ));
            }
            let unit_price = match item.unit_price {
                Some(price) if price < 0 => {
                    return Err(DomainError::validation_field(
                        "items",
                        "Harga satuan tidak boleh negatif.",
                    ));
                }
                other => other,
            };
            items.push(NewOrderItem {
                product_id,
                quantity: quantity_raw as i32,
                unit_price,
            });
        }

        Ok(NewOrder {
            customer_name,
            customer_phone,
            customer_address,
            notes,
            payment_account_id,
            items,
        })
    }
}

impl UpdateOrderRequest {
    pub fn into_update_order(self) -> Result<UpdateOrder, DomainError> {
        let requested_status = match self.status {
            PatchField::Missing => None,
            PatchField::Null => {
                return Err(DomainError::validation_field(
                    "status",
                    "Status pesanan wajib diisi.",
                ));
            }
            PatchField::Value(value) => {
                if !is_valid_order_status(&value) {
                    return Err(DomainError::validation_field(
                        "status",
                        "Status pesanan tidak valid.",
                    ));
                }
                Some(value)
            }
        };

        let requested_payment = match self.payment_status {
            PatchField::Missing => None,
            PatchField::Null => {
                return Err(DomainError::validation_field(
                    "paymentStatus",
                    "Status pembayaran wajib diisi.",
                ));
            }
            PatchField::Value(value) => {
                if !is_valid_payment_status(&value) {
                    return Err(DomainError::validation_field(
                        "paymentStatus",
                        "Status pembayaran tidak valid.",
                    ));
                }
                Some(value)
            }
        };

        let notes = match self.notes {
            PatchField::Missing => None,
            PatchField::Null => Some(None),
            PatchField::Value(value) => Some(Some(limited_text_field(
                &value,
                "notes",
                "Catatan",
                MAX_NOTES_CHARS,
            )?)),
        };

        let payment_account_id = match self.payment_account_id {
            PatchField::Missing => None,
            PatchField::Null => {
                return Err(DomainError::validation_field(
                    "paymentAccountId",
                    "Akun pembayaran tidak dapat dihapus.",
                ));
            }
            PatchField::Value(value) => Some(normalize_uuid_field(
                &value,
                "paymentAccountId",
                "Format ID akun pembayaran tidak valid.",
            )?),
        };

        Ok(UpdateOrder {
            requested_status,
            requested_payment,
            notes,
            payment_account_id,
        })
    }
}

impl ListOrdersParams {
    pub fn validate(self) -> Result<ListOrdersInput, DomainError> {
        let status = match self.status {
            Some(value) if is_valid_order_status(&value) => Some(value),
            Some(_) => {
                return Err(DomainError::validation_field(
                    "status",
                    "Status pesanan tidak valid.",
                ));
            }
            None => None,
        };
        let payment_status = match self.payment_status {
            Some(value) if is_valid_payment_status(&value) => Some(value),
            Some(_) => {
                return Err(DomainError::validation_field(
                    "paymentStatus",
                    "Status pembayaran tidak valid.",
                ));
            }
            None => None,
        };
        let search = self
            .search
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());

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

        Ok(ListOrdersInput {
            page,
            limit,
            offset,
            status,
            payment_status,
            search,
        })
    }
}
