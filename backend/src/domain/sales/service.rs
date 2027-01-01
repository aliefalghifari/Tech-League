//! Service pesanan: create/list/detail/update dengan transaksi dan efek stok.

use postgres::{Client, GenericClient, Row, Transaction};
use serde_json::{Map, Value, json};

use crate::domain::DomainError;
use crate::domain::finance;
use crate::domain::inventory;
use crate::domain::repository::{row_bool, row_i32, row_i64, row_opt_string, row_string};
use crate::domain::sales::state::{allowed_payment_transition, allowed_status_transition};

pub struct NewOrderItem {
    pub product_id: String,
    pub quantity: i32,
    pub unit_price: Option<i64>,
}

pub struct NewOrder {
    pub customer_name: String,
    pub customer_phone: Option<String>,
    pub customer_address: Option<String>,
    pub notes: Option<String>,
    pub payment_account_id: String,
    pub items: Vec<NewOrderItem>,
}

pub struct UpdateOrder {
    pub requested_status: Option<String>,
    pub requested_payment: Option<String>,
    pub notes: Option<Option<String>>,
    pub payment_account_id: Option<String>,
}

fn base_order_json(row: &Row) -> Result<Map<String, Value>, DomainError> {
    let mut object = Map::new();
    object.insert("id".to_owned(), json!(row_string(row, "id")?));
    object.insert(
        "orderNumber".to_owned(),
        json!(row_string(row, "order_number")?),
    );
    object.insert(
        "customerName".to_owned(),
        json!(row_string(row, "customer_name")?),
    );
    object.insert(
        "customerPhone".to_owned(),
        json!(row_opt_string(row, "customer_phone")?),
    );
    object.insert(
        "customerAddress".to_owned(),
        json!(row_opt_string(row, "customer_address")?),
    );
    object.insert("status".to_owned(), json!(row_string(row, "status")?));
    object.insert(
        "paymentStatus".to_owned(),
        json!(row_string(row, "payment_status")?),
    );
    object.insert(
        "totalAmount".to_owned(),
        json!(row_i64(row, "total_amount")?),
    );
    object.insert("notes".to_owned(), json!(row_opt_string(row, "notes")?));
    let payment_account_id = row_opt_string(row, "payment_account_id")?;
    let payment_account = match (
        payment_account_id.as_deref(),
        row_opt_string(row, "payment_account_name")?,
        row_opt_string(row, "payment_account_type")?,
    ) {
        (Some(id), Some(name), Some(account_type)) => json!({
            "id": id,
            "name": name,
            "accountType": account_type,
        }),
        _ => Value::Null,
    };
    object.insert("paymentAccountId".to_owned(), json!(payment_account_id));
    object.insert("paymentAccount".to_owned(), payment_account);
    object.insert("paidAt".to_owned(), json!(row_opt_string(row, "paid_at")?));
    object.insert(
        "createdAt".to_owned(),
        json!(row_string(row, "created_at")?),
    );
    object.insert(
        "updatedAt".to_owned(),
        json!(row_string(row, "updated_at")?),
    );
    Ok(object)
}

fn fetch_order<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    order_id: &str,
) -> Result<Option<Value>, DomainError> {
    let row = client
        .query_opt(
            "SELECT o.id::text AS id, o.order_number, o.customer_name, o.customer_phone,
                    o.customer_address, o.status, o.payment_status, o.total_amount, o.notes,
                    o.payment_account_id::text AS payment_account_id,
                    fa.name AS payment_account_name,
                    fa.account_type AS payment_account_type,
                    to_char(o.paid_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS paid_at,
                    to_char(o.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at,
                    to_char(o.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS updated_at
             FROM orders o
             LEFT JOIN financial_accounts fa
                    ON fa.id = o.payment_account_id AND fa.store_id = o.store_id
             WHERE o.id = $1::text::uuid AND o.store_id = $2::text::uuid",
            &[&order_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut object = base_order_json(&row)?;

    let items = client
        .query(
            "SELECT oi.id::text AS id, oi.product_id::text AS product_id,
                    p.sku, p.name, oi.quantity, oi.unit_price, oi.line_total
             FROM order_items oi
             JOIN products p ON p.id = oi.product_id
             WHERE oi.order_id = $1::text::uuid
             ORDER BY oi.created_at ASC, oi.id ASC",
            &[&order_id],
        )
        .map_err(DomainError::from)?;
    let mut item_values = Vec::with_capacity(items.len());
    for item in &items {
        item_values.push(json!({
            "id": row_string(item, "id")?,
            "productId": row_string(item, "product_id")?,
            "sku": row_string(item, "sku")?,
            "name": row_string(item, "name")?,
            "quantity": row_i32(item, "quantity")?,
            "unitPrice": row_i64(item, "unit_price")?,
            "lineTotal": row_i64(item, "line_total")?,
        }));
    }
    object.insert("items".to_owned(), Value::Array(item_values));
    Ok(Some(Value::Object(object)))
}

pub fn list_orders<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    page: i64,
    limit: i64,
    offset: i64,
    status: Option<&str>,
    payment_status: Option<&str>,
    search: Option<&str>,
) -> Result<Value, DomainError> {
    let total: i64 = client
        .query_one(
            "SELECT count(*)::bigint AS total
             FROM orders o
             WHERE o.store_id = $1::text::uuid
               AND ($2::text IS NULL OR o.status = $2::text)
               AND ($3::text IS NULL OR o.payment_status = $3::text)
               AND ($4::text IS NULL
                    OR position(lower($4::text) in lower(o.order_number)) > 0
                    OR position(lower($4::text) in lower(o.customer_name)) > 0)",
            &[&store_id, &status, &payment_status, &search],
        )
        .map_err(DomainError::from)?
        .try_get("total")
        .map_err(|err| DomainError::internal(format!("kolom total: {err}")))?;

    let rows = client
        .query(
            "SELECT o.id::text AS id, o.order_number, o.customer_name, o.customer_phone,
                    o.customer_address, o.status, o.payment_status, o.total_amount, o.notes,
                    o.payment_account_id::text AS payment_account_id,
                    fa.name AS payment_account_name,
                    fa.account_type AS payment_account_type,
                    to_char(o.paid_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS paid_at,
                    to_char(o.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at,
                    to_char(o.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS updated_at,
                    (SELECT coalesce(sum(oi.quantity), 0)::bigint
                     FROM order_items oi WHERE oi.order_id = o.id) AS item_count
             FROM orders o
             LEFT JOIN financial_accounts fa
                    ON fa.id = o.payment_account_id AND fa.store_id = o.store_id
             WHERE o.store_id = $1::text::uuid
               AND ($2::text IS NULL OR o.status = $2::text)
               AND ($3::text IS NULL OR o.payment_status = $3::text)
               AND ($4::text IS NULL
                    OR position(lower($4::text) in lower(o.order_number)) > 0
                    OR position(lower($4::text) in lower(o.customer_name)) > 0)
             ORDER BY o.created_at DESC, o.id DESC
             LIMIT $5 OFFSET $6",
            &[
                &store_id,
                &status,
                &payment_status,
                &search,
                &limit,
                &offset,
            ],
        )
        .map_err(DomainError::from)?;

    let mut data = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut object = base_order_json(row)?;
        object.insert("itemCount".to_owned(), json!(row_i64(row, "item_count")?));
        data.push(Value::Object(object));
    }
    Ok(json!({
        "data": data,
        "meta": { "page": page, "limit": limit, "total": total }
    }))
}

pub fn create_order(
    client: &mut Client,
    store_id: &str,
    input: NewOrder,
) -> Result<Value, DomainError> {
    let mut tx = client.transaction().map_err(DomainError::from)?;
    let order = create_order_in_tx(&mut tx, store_id, input)?;
    tx.commit().map_err(DomainError::from)?;
    Ok(order)
}

/// Variasi `create_order` yang berjalan di dalam transaksi pemanggil
/// (dipakai runtime Axum agar lock otorisasi dan mutasi order atomik).
pub fn create_order_in_tx<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    input: NewOrder,
) -> Result<Value, DomainError> {
    struct ResolvedItem {
        product_id: String,
        quantity: i32,
        unit_price: i64,
    }

    // Kunci baris toko agar penomoran order unik per toko tanpa advisory hash global.
    client
        .query_one(
            "SELECT 1 FROM stores WHERE id = $1::text::uuid FOR UPDATE",
            &[&store_id],
        )
        .map_err(DomainError::from)?;
    finance::validate_order_payment_account(client, store_id, &input.payment_account_id)?;

    let mut resolved = Vec::with_capacity(input.items.len());
    let mut total_amount: i64 = 0;
    for item in &input.items {
        let row = client
            .query_opt(
                "SELECT sku, price, is_active
                 FROM products
                 WHERE id = $1::text::uuid AND store_id = $2::text::uuid",
                &[&item.product_id, &store_id],
            )
            .map_err(DomainError::from)?;
        let Some(row) = row else {
            return Err(DomainError::not_found("Produk tidak ditemukan."));
        };
        if !row_bool(&row, "is_active")? {
            let sku = row_string(&row, "sku")?;
            return Err(DomainError::validation_field(
                "items",
                format!("Produk {sku} tidak aktif."),
            ));
        }
        let default_price = row_i64(&row, "price")?;
        let unit_price = item.unit_price.unwrap_or(default_price);
        let line_total = i64::from(item.quantity)
            .checked_mul(unit_price)
            .ok_or_else(|| DomainError::validation_field("items", "Total item terlalu besar."))?;
        total_amount = total_amount.checked_add(line_total).ok_or_else(|| {
            DomainError::validation_field("items", "Total Pesanan terlalu besar.")
        })?;
        resolved.push(ResolvedItem {
            product_id: item.product_id.clone(),
            quantity: item.quantity,
            unit_price,
        });
    }

    let next_number: i64 = client
        .query_one(
            "SELECT COALESCE(MAX(substring(order_number FROM '^INV-([0-9]+)$')::bigint), 0) + 1 AS next_number
             FROM orders WHERE store_id = $1::text::uuid",
            &[&store_id],
        )
        .map_err(DomainError::from)?
        .try_get("next_number")
        .map_err(|err| DomainError::internal(format!("kolom next_number: {err}")))?;
    let order_number = format!("INV-{next_number}");

    let order_row = client
        .query_one(
            "INSERT INTO orders (store_id, order_number, customer_name, customer_phone,
                                 customer_address, total_amount, notes, payment_account_id)
             VALUES ($1::text::uuid, $2, $3, $4, $5, $6, $7, $8::text::uuid)
             RETURNING id::text AS id",
            &[
                &store_id,
                &order_number,
                &input.customer_name,
                &input.customer_phone,
                &input.customer_address,
                &total_amount,
                &input.notes,
                &input.payment_account_id,
            ],
        )
        .map_err(DomainError::from)?;
    let order_id = row_string(&order_row, "id")?;

    for item in &resolved {
        client
            .execute(
                "INSERT INTO order_items (order_id, product_id, quantity, unit_price)
                 VALUES ($1::text::uuid, $2::text::uuid, $3, $4)",
                &[
                    &order_id,
                    &item.product_id,
                    &item.quantity,
                    &item.unit_price,
                ],
            )
            .map_err(DomainError::from)?;
    }

    let order = fetch_order(client, store_id, &order_id)?
        .ok_or_else(|| DomainError::internal("pesanan baru tidak ditemukan"))?;
    Ok(order)
}

pub fn order_detail<C: GenericClient>(
    client: &mut C,
    store_id: &str,
    order_id: &str,
) -> Result<Option<Value>, DomainError> {
    fetch_order(client, store_id, order_id)
}

pub fn update_order(
    client: &mut Client,
    store_id: &str,
    user_id: &str,
    order_id: &str,
    input: UpdateOrder,
) -> Result<Value, DomainError> {
    let mut tx = client.transaction().map_err(DomainError::from)?;
    let order = update_order_in_tx(&mut tx, store_id, user_id, order_id, input)?;
    tx.commit().map_err(DomainError::from)?;
    Ok(order)
}

/// Variasi `update_order` yang berjalan di dalam transaksi pemanggil yang sudah
/// memegang lock otorisasi (`users` → `store_members`).
pub fn update_order_in_tx(
    tx: &mut Transaction<'_>,
    store_id: &str,
    user_id: &str,
    order_id: &str,
    input: UpdateOrder,
) -> Result<Value, DomainError> {
    let (notes_sent, notes_value) = match input.notes {
        Some(value) => (true, value),
        None => (false, None),
    };
    let row = tx
        .query_opt(
            "SELECT status, payment_status, payment_account_id::text AS payment_account_id
             FROM orders
             WHERE id = $1::text::uuid AND store_id = $2::text::uuid
             FOR UPDATE",
            &[&order_id, &store_id],
        )
        .map_err(DomainError::from)?;
    let Some(row) = row else {
        return Err(DomainError::not_found("Pesanan tidak ditemukan."));
    };
    let current_status = row_string(&row, "status")?;
    let current_payment = row_string(&row, "payment_status")?;
    let current_payment_account = row_opt_string(&row, "payment_account_id")?;

    let mut new_status = current_status.clone();
    if let Some(target) = input.requested_status {
        if !allowed_status_transition(&current_status, &target) {
            return Err(DomainError::invalid_transition(
                "Perubahan status pesanan tidak diizinkan.",
            ));
        }
        new_status = target;
    }

    let mut new_payment = current_payment.clone();
    if let Some(target) = input.requested_payment {
        if !allowed_payment_transition(&current_payment, &target) {
            return Err(DomainError::invalid_transition(
                "Perubahan status pembayaran tidak diizinkan.",
            ));
        }
        new_payment = target;
    }
    let mark_paid = current_payment == "unpaid" && new_payment == "paid";
    let mark_completed = current_status != "completed" && new_status == "completed";

    let mut new_payment_account: Option<String> = None;
    if let Some(target_account) = input.payment_account_id {
        let unchanged = current_payment_account.as_deref() == Some(target_account.as_str());
        if !unchanged {
            if current_payment != "unpaid" {
                return Err(DomainError::conflict(
                    "Akun pembayaran tidak dapat diubah setelah pesanan dibayar.",
                ));
            }
            let has_movement = tx
                .query_opt(
                    "SELECT 1 AS present
                     FROM financial_cash_movements m
                     JOIN financial_transactions t
                       ON t.id = m.transaction_id AND t.store_id = m.store_id
                     WHERE m.store_id = $1::text::uuid
                       AND t.order_id = $2::text::uuid
                     LIMIT 1",
                    &[&store_id, &order_id],
                )
                .map_err(DomainError::from)?;
            if has_movement.is_some() {
                return Err(DomainError::conflict(
                    "Akun pembayaran tidak dapat diubah karena pesanan sudah memiliki pergerakan kas.",
                ));
            }
            finance::validate_order_payment_account(tx, store_id, &target_account)?;
            new_payment_account = Some(target_account);
        }
    }

    if current_status != "shipped" && new_status == "shipped" {
        let items = tx
            .query(
                "SELECT product_id::text AS product_id, sum(quantity)::bigint AS quantity
                 FROM order_items
                 WHERE order_id = $1::text::uuid
                 GROUP BY product_id
                 ORDER BY product_id ASC",
                &[&order_id],
            )
            .map_err(DomainError::from)?;
        let mut aggregated = Vec::with_capacity(items.len());
        for item in &items {
            let product_id = row_string(item, "product_id")?;
            let quantity = row_i64(item, "quantity")?;
            if quantity > i64::from(i32::MAX) {
                return Err(DomainError::insufficient_stock(
                    "Stok tidak mencukupi untuk mengirim pesanan.",
                ));
            }
            aggregated.push((product_id, quantity as i32));
        }
        inventory::deduct_for_sale(tx, store_id, user_id, order_id, &aggregated)?;
    }

    tx.execute(
        "UPDATE orders
         SET status = $3,
             payment_status = $4,
             notes = CASE WHEN $5::boolean THEN $6::text ELSE notes END,
             paid_at = CASE WHEN $7::boolean THEN now() ELSE paid_at END,
             payment_account_id = COALESCE($8::text::uuid, payment_account_id)
         WHERE id = $1::text::uuid AND store_id = $2::text::uuid",
        &[
            &order_id,
            &store_id,
            &new_status,
            &new_payment,
            &notes_sent,
            &notes_value,
            &mark_paid,
            &new_payment_account,
        ],
    )
    .map_err(DomainError::from)?;

    if mark_completed {
        // Pembayaran dianggap aktual bila order sudah paid sebelum completion
        // atau menjadi paid pada transisi yang sama.
        let create_inflow = current_payment == "paid" || new_payment == "paid";
        finance::record_order_completion(tx, store_id, user_id, order_id, create_inflow)?;
    } else if current_status == "completed" && mark_paid {
        finance::record_order_payment_inflow(tx, store_id, user_id, order_id)?;
    }

    let order = fetch_order(tx, store_id, order_id)?
        .ok_or_else(|| DomainError::internal("pesanan tidak ditemukan setelah update"))?;
    Ok(order)
}
