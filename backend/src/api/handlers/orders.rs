//! Endpoint pesanan: daftar, buat, detail, ubah status/pembayaran/catatan.

use postgres::Client;
use serde_json::Value;

use crate::api::error::ApiError;
use crate::api::http::{Request, Response};
use crate::api::validate::{
    Pagination, optional_nullable_string_limited, required_i64, required_string,
    required_trimmed_text, validate_uuid,
};
use crate::auth::AuthContext;
use crate::domain::sales::service::{self, NewOrder, NewOrderItem, UpdateOrder};
use crate::domain::sales::{is_valid_order_status, is_valid_payment_status};

const MAX_ADDRESS_CHARS: usize = 500;
const MAX_NOTES_CHARS: usize = 1000;

pub fn list(
    client: &mut Client,
    auth: &AuthContext,
    request: &Request,
) -> Result<Response, ApiError> {
    let pagination = Pagination::from_request(request)?;
    let status = match request.query_param("status") {
        Some(value) if is_valid_order_status(value) => Some(value.to_owned()),
        Some(_) => {
            return Err(ApiError::validation_field(
                "status",
                "Status pesanan tidak valid.",
            ));
        }
        None => None,
    };
    let payment_status = match request.query_param("paymentStatus") {
        Some(value) if is_valid_payment_status(value) => Some(value.to_owned()),
        Some(_) => {
            return Err(ApiError::validation_field(
                "paymentStatus",
                "Status pembayaran tidak valid.",
            ));
        }
        None => None,
    };
    let search = request
        .query_param("search")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    let body = service::list_orders(
        client,
        &auth.store_id,
        pagination.page,
        pagination.limit,
        pagination.offset,
        status.as_deref(),
        payment_status.as_deref(),
        search.as_deref(),
    )?;
    Ok(Response::json(200, body))
}

pub fn create(
    client: &mut Client,
    auth: &AuthContext,
    request: &Request,
) -> Result<Response, ApiError> {
    let object = request.json_object()?;
    let customer_name = required_trimmed_text(&object, "customerName", "Nama pelanggan", 1, 120)?;
    let payment_account_id = validate_uuid(
        &required_string(&object, "paymentAccountId", "Akun pembayaran")?,
        "paymentAccountId",
    )?;
    let customer_phone = match optional_nullable_string_limited(
        &object,
        "customerPhone",
        "Telepon pelanggan",
        30,
    )? {
        Some(Some(raw)) => {
            let trimmed = raw.trim();
            let length = trimmed.chars().count();
            if !(5..=30).contains(&length) {
                return Err(ApiError::validation_field(
                    "customerPhone",
                    "Telepon pelanggan harus 5–30 karakter.",
                ));
            }
            Some(trimmed.to_owned())
        }
        Some(None) | None => None,
    };
    let customer_address = optional_nullable_string_limited(
        &object,
        "customerAddress",
        "Alamat pelanggan",
        MAX_ADDRESS_CHARS,
    )?
    .flatten();
    let notes =
        optional_nullable_string_limited(&object, "notes", "Catatan", MAX_NOTES_CHARS)?.flatten();

    let items_value = match object.get("items") {
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(ApiError::validation_field(
                "items",
                "Item pesanan harus berupa array.",
            ));
        }
        None => {
            return Err(ApiError::validation_field(
                "items",
                "Item pesanan wajib diisi.",
            ));
        }
    };
    if items_value.is_empty() || items_value.len() > 100 {
        return Err(ApiError::validation_field(
            "items",
            "Item pesanan harus 1–100 baris.",
        ));
    }
    let mut items = Vec::with_capacity(items_value.len());
    for item in items_value {
        let Value::Object(item_object) = item else {
            return Err(ApiError::validation_field(
                "items",
                "Setiap item pesanan harus berupa objek.",
            ));
        };
        let product_id = validate_uuid(
            &required_string(item_object, "productId", "Produk")?,
            "items",
        )?;
        let quantity_raw = required_i64(item_object, "quantity", "Jumlah")?;
        if quantity_raw < 1 || quantity_raw > i64::from(i32::MAX) {
            return Err(ApiError::validation_field(
                "items",
                "Jumlah item harus bilangan bulat minimal 1.",
            ));
        }
        let unit_price = match item_object.get("unitPrice") {
            None | Some(Value::Null) => None,
            Some(_) => {
                let price = required_i64(item_object, "unitPrice", "Harga satuan")?;
                if price < 0 {
                    return Err(ApiError::validation_field(
                        "items",
                        "Harga satuan tidak boleh negatif.",
                    ));
                }
                Some(price)
            }
        };
        items.push(NewOrderItem {
            product_id,
            quantity: quantity_raw as i32,
            unit_price,
        });
    }

    let order = service::create_order(
        client,
        &auth.store_id,
        NewOrder {
            customer_name,
            customer_phone,
            customer_address,
            notes,
            payment_account_id,
            items,
        },
    )?;
    Ok(Response::json(201, order))
}

pub fn detail(client: &mut Client, auth: &AuthContext, raw_id: &str) -> Result<Response, ApiError> {
    let order_id = validate_uuid(raw_id, "id")?;
    match service::order_detail(client, &auth.store_id, &order_id)? {
        Some(order) => Ok(Response::json(200, order)),
        None => Err(ApiError::not_found("Pesanan tidak ditemukan.")),
    }
}

pub fn update(
    client: &mut Client,
    auth: &AuthContext,
    raw_id: &str,
    request: &Request,
) -> Result<Response, ApiError> {
    let order_id = validate_uuid(raw_id, "id")?;
    let object = request.json_object()?;

    let requested_status = if object.contains_key("status") {
        let value = required_string(&object, "status", "Status pesanan")?;
        if !is_valid_order_status(&value) {
            return Err(ApiError::validation_field(
                "status",
                "Status pesanan tidak valid.",
            ));
        }
        Some(value)
    } else {
        None
    };
    let requested_payment = if object.contains_key("paymentStatus") {
        let value = required_string(&object, "paymentStatus", "Status pembayaran")?;
        if !is_valid_payment_status(&value) {
            return Err(ApiError::validation_field(
                "paymentStatus",
                "Status pembayaran tidak valid.",
            ));
        }
        Some(value)
    } else {
        None
    };
    let notes = optional_nullable_string_limited(&object, "notes", "Catatan", MAX_NOTES_CHARS)?;
    let payment_account_id = if object.contains_key("paymentAccountId") {
        Some(validate_uuid(
            &required_string(&object, "paymentAccountId", "Akun pembayaran")?,
            "paymentAccountId",
        )?)
    } else {
        None
    };

    let order = service::update_order(
        client,
        &auth.store_id,
        &auth.user_id,
        &order_id,
        UpdateOrder {
            requested_status,
            requested_payment,
            notes,
            payment_account_id,
        },
    )?;
    Ok(Response::json(200, order))
}
