//! Integration test FIN-02: pencatatan pendapatan order dan cash inflow pada
//! PostgreSQL nyata, termasuk atomicity, idempotency, isolasi toko, dan regresi
//! pengurangan stok saat order menjadi `shipped`.
//!
//! Dilewati di lokal bila `TEST_DATABASE_URL` tidak di-set; pada CI/wajib test
//! database env tersebut wajib tersedia. Fixture di-commit lalu dibersihkan;
//! skenario konkuren memakai koneksi dan transaksi PostgreSQL terpisah.

mod common;

use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use postgres::error::SqlState;
use postgres::{Client, Row};
use serde_json::Value;
use tech_league_backend::db;
use tech_league_backend::domain::DomainError;
use tech_league_backend::domain::finance;
use tech_league_backend::domain::sales::service::{self, NewOrder, NewOrderItem, UpdateOrder};

const INITIAL_STOCK: i32 = 10;
const PRODUCT_PRICE: i64 = 125_000;

fn database_url() -> Option<String> {
    common::optional_test_database_url("fin02_income_recording")
}

fn connect_url(database_url: &str) -> Client {
    let mut client = db::connect(database_url).expect("koneksi ke PostgreSQL test harus berhasil");
    client
        .batch_execute("SET statement_timeout = '20s'")
        .expect("set statement timeout");
    client
}

fn unique_suffix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("fin02-{tag}-{}-{nanos}", std::process::id())
}

struct Fixture {
    store_id: String,
    owner_id: String,
    outsider_id: String,
    category_id: String,
    account_id: String,
    product_id: String,
}

fn setup_store(client: &mut Client, tag: &str) -> Fixture {
    let suffix = unique_suffix(tag);
    let mut tx = client.transaction().expect("mulai transaksi fixture");
    let store_id: String = tx
        .query_one(
            "INSERT INTO stores (name, category_id)
             SELECT $1, id FROM store_categories WHERE code = 'fashion'
             RETURNING id::text",
            &[&format!("Toko FIN02 {suffix}")],
        )
        .expect("insert store fixture")
        .get(0);
    // Kolom legacy `users.store_id` diisi hanya agar trigger stock_movements
    // lama (di luar scope FIN-02) menerima pengurangan stok saat shipped;
    // otorisasi aktor FIN-02 tetap hanya membaca `store_members`.
    let owner_id: String = tx
        .query_one(
            "INSERT INTO users (store_id, full_name, email, password_hash, platform_role, is_active)
             VALUES ($1::text::uuid, 'Pemilik FIN02', $2, 'test-hash', 'user', true)
             RETURNING id::text",
            &[&store_id, &format!("owner-{suffix}@example.test")],
        )
        .expect("insert owner fixture")
        .get(0);
    let outsider_id: String = tx
        .query_one(
            "INSERT INTO users (full_name, email, password_hash, platform_role, is_active)
             VALUES ('Bukan Anggota', $1, 'test-hash', 'user', true)
             RETURNING id::text",
            &[&format!("outsider-{suffix}@example.test")],
        )
        .expect("insert outsider fixture")
        .get(0);
    tx.execute(
        "INSERT INTO store_members (user_id, store_id, role)
         VALUES ($1::text::uuid, $2::text::uuid, 'owner')",
        &[&owner_id, &store_id],
    )
    .expect("insert owner membership");
    let defaults = finance::provision_store_defaults(&mut tx, &store_id)
        .expect("provision default finansial toko");
    let product_id: String = tx
        .query_one(
            "INSERT INTO products (store_id, sku, name, price)
             VALUES ($1::text::uuid, 'FIN02SKU', 'Produk FIN02', $2)
             RETURNING id::text",
            &[&store_id, &PRODUCT_PRICE],
        )
        .expect("insert product fixture")
        .get(0);
    tx.execute(
        "INSERT INTO inventory (product_id, quantity, reorder_level)
         VALUES ($1::text::uuid, $2, 2)",
        &[&product_id, &INITIAL_STOCK],
    )
    .expect("insert inventory fixture");
    tx.commit().expect("commit fixture");

    Fixture {
        store_id,
        owner_id,
        outsider_id,
        category_id: defaults.income_category_id,
        account_id: defaults.default_account_id,
        product_id,
    }
}

fn cleanup_fixture(client: &mut Client, fixture: &Fixture) {
    let mut tx = client.transaction().expect("mulai transaksi cleanup");
    for (statement, params) in [
        (
            "DELETE FROM financial_cash_movements WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM financial_transactions WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM stock_movements
             WHERE product_id IN (SELECT id FROM products WHERE store_id = $1::text::uuid)",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM order_items
             WHERE order_id IN (SELECT id FROM orders WHERE store_id = $1::text::uuid)",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM orders WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM inventory
             WHERE product_id IN (SELECT id FROM products WHERE store_id = $1::text::uuid)",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM products WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM financial_accounts WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM financial_categories WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
        (
            "DELETE FROM store_members WHERE store_id = $1::text::uuid",
            vec![fixture.store_id.as_str()],
        ),
    ] {
        let refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
            params.iter().map(|value| value as _).collect();
        tx.execute(statement, &refs)
            .unwrap_or_else(|err| panic!("cleanup gagal `{statement}`: {err}"));
    }
    for user_id in [&fixture.owner_id, &fixture.outsider_id] {
        tx.execute("DELETE FROM users WHERE id = $1::text::uuid", &[user_id])
            .expect("cleanup user fixture");
    }
    tx.execute(
        "DELETE FROM stores WHERE id = $1::text::uuid",
        &[&fixture.store_id],
    )
    .expect("cleanup store fixture");
    tx.commit().expect("commit cleanup");
}

fn patch(
    client: &mut Client,
    store_id: &str,
    actor_id: &str,
    order_id: &str,
    status: Option<&str>,
    payment: Option<&str>,
) -> Result<Value, DomainError> {
    service::update_order(
        client,
        store_id,
        actor_id,
        order_id,
        UpdateOrder {
            requested_status: status.map(str::to_owned),
            requested_payment: payment.map(str::to_owned),
            notes: None,
            payment_account_id: None,
        },
    )
}

fn create_order(
    client: &mut Client,
    fixture: &Fixture,
    quantity: i32,
    unit_price: Option<i64>,
) -> String {
    let order = service::create_order(
        client,
        &fixture.store_id,
        NewOrder {
            customer_name: "Pelanggan FIN02".to_owned(),
            customer_phone: None,
            customer_address: None,
            notes: None,
            payment_account_id: fixture.account_id.clone(),
            items: vec![NewOrderItem {
                product_id: fixture.product_id.clone(),
                quantity,
                unit_price,
            }],
        },
    )
    .expect("buat order fixture");
    order["id"].as_str().expect("id order fixture").to_owned()
}

fn advance_to_shipped(
    client: &mut Client,
    fixture: &Fixture,
    order_id: &str,
    paid_before_completion: bool,
) {
    patch(
        client,
        &fixture.store_id,
        &fixture.owner_id,
        order_id,
        Some("waiting_qc"),
        None,
    )
    .expect("transisi waiting_qc");
    if paid_before_completion {
        patch(
            client,
            &fixture.store_id,
            &fixture.owner_id,
            order_id,
            None,
            Some("paid"),
        )
        .expect("transisi paid sebelum completion");
    }
    patch(
        client,
        &fixture.store_id,
        &fixture.owner_id,
        order_id,
        Some("processing"),
        None,
    )
    .expect("transisi processing");
    patch(
        client,
        &fixture.store_id,
        &fixture.owner_id,
        order_id,
        Some("shipped"),
        None,
    )
    .expect("transisi shipped");
}

fn count_for_store(client: &mut Client, table: &str, store_id: &str) -> i64 {
    let sql = format!("SELECT count(*)::bigint FROM {table} WHERE store_id = $1::text::uuid");
    client
        .query_one(&sql, &[&store_id])
        .expect("hitung baris")
        .get(0)
}

fn count_for_order(client: &mut Client, table: &str, order_id: &str) -> i64 {
    let sql = format!("SELECT count(*)::bigint FROM {table} WHERE order_id = $1::text::uuid");
    client
        .query_one(&sql, &[&order_id])
        .expect("hitung baris")
        .get(0)
}

fn order_state(client: &mut Client, order_id: &str) -> (String, String, Option<String>) {
    let row = client
        .query_one(
            "SELECT status, payment_status,
                    to_char(paid_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS paid_at
             FROM orders WHERE id = $1::text::uuid",
            &[&order_id],
        )
        .expect("baca state order");
    (
        row.get("status"),
        row.get("payment_status"),
        row.get("paid_at"),
    )
}

fn inventory_quantity(client: &mut Client, product_id: &str) -> i32 {
    client
        .query_one(
            "SELECT quantity FROM inventory WHERE product_id = $1::text::uuid",
            &[&product_id],
        )
        .expect("baca inventory")
        .get(0)
}

fn db_now_us(client: &mut Client) -> i64 {
    client
        .query_one(
            "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000000)::bigint AS now_us",
            &[],
        )
        .expect("baca clock_timestamp")
        .get("now_us")
}

fn timestamp_us(row: &Row, column: &str) -> i64 {
    row.get(column)
}

fn transaction_detail(client: &mut Client, order_id: &str) -> Row {
    client
        .query_one(
            "SELECT id::text AS id, category_id::text AS category_id,
                    created_by::text AS created_by, transaction_type, source_type,
                    order_id::text AS order_id, amount, status,
                    floor(extract(epoch FROM occurred_at) * 1000000)::bigint AS occurred_us
             FROM financial_transactions
             WHERE order_id = $1::text::uuid AND source_type = 'order_completion'",
            &[&order_id],
        )
        .expect("baca transaksi order_completion")
}

fn movement_detail(client: &mut Client, order_id: &str) -> Row {
    client
        .query_one(
            "SELECT m.id::text AS id, m.transaction_id::text AS transaction_id,
                    m.account_id::text AS account_id, m.created_by::text AS created_by,
                    m.direction, m.amount, m.idempotency_key,
                    floor(extract(epoch FROM m.occurred_at) * 1000000)::bigint AS occurred_us
             FROM financial_cash_movements m
             JOIN financial_transactions t ON t.id = m.transaction_id
             WHERE t.order_id = $1::text::uuid AND t.source_type = 'order_completion'",
            &[&order_id],
        )
        .expect("baca cash movement order")
}

#[test]
fn shipped_deducts_stock_without_revenue_and_cancelled_has_no_revenue() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "shipped");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);

    assert_eq!(inventory_quantity(&mut client, &fx.product_id), 8);
    let sale_movements: i64 = client
        .query_one(
            "SELECT count(*)::bigint AS total
             FROM stock_movements
             WHERE product_id = $1::text::uuid
               AND reference_id = $2::text::uuid
               AND reason = 'sale' AND delta = -2",
            &[&fx.product_id, &order_id],
        )
        .expect("hitung stock movement sale")
        .get("total");
    assert_eq!(sale_movements, 1);
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    let cancelled_id = create_order(&mut client, &fx, 1, None);
    patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &cancelled_id,
        Some("cancelled"),
        None,
    )
    .expect("batalkan order pending");
    assert_eq!(order_state(&mut client, &cancelled_id).0, "cancelled");
    assert_eq!(
        count_for_order(&mut client, "financial_transactions", &cancelled_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn completed_unpaid_records_single_income_without_inflow() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "unpaid");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);
    let before_us = db_now_us(&mut client);
    let completed = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect("complete order unpaid");
    let after_us = db_now_us(&mut client);

    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["paymentStatus"], "unpaid");
    assert!(completed["paidAt"].is_null());
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    let tx = transaction_detail(&mut client, &order_id);
    assert_eq!(tx.get::<_, String>("transaction_type"), "income");
    assert_eq!(tx.get::<_, String>("source_type"), "order_completion");
    assert_eq!(tx.get::<_, String>("status"), "posted");
    assert_eq!(tx.get::<_, i64>("amount"), 2 * PRODUCT_PRICE);
    assert_eq!(tx.get::<_, String>("category_id"), fx.category_id);
    assert_eq!(tx.get::<_, String>("created_by"), fx.owner_id);
    let occurred_us = timestamp_us(&tx, "occurred_us");
    assert!(
        occurred_us >= before_us && occurred_us <= after_us,
        "occurred_at completion di luar rentang transisi: {occurred_us} not in [{before_us}, {after_us}]"
    );

    // Completion berulang ditolak dan tidak menciptakan transaksi kedua.
    let repeated = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("completion berulang harus ditolak");
    assert!(matches!(repeated, DomainError::InvalidTransition(_)));
    assert_eq!(
        count_for_order(&mut client, "financial_transactions", &order_id),
        1
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn paid_before_completion_records_income_and_inflow_at_paid_at() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "paid-before");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, true);
    let paid_row = client
        .query_one(
            "SELECT floor(extract(epoch FROM paid_at) * 1000000)::bigint AS paid_us
             FROM orders WHERE id = $1::text::uuid",
            &[&order_id],
        )
        .expect("baca paid_at");
    let paid_us: i64 = paid_row.get("paid_us");

    let before_us = db_now_us(&mut client);
    let completed = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect("complete order yang sudah paid");
    let after_us = db_now_us(&mut client);
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["paymentStatus"], "paid");

    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );
    let tx = transaction_detail(&mut client, &order_id);
    let tx_occurred_us = timestamp_us(&tx, "occurred_us");
    assert!(
        tx_occurred_us >= before_us && tx_occurred_us <= after_us,
        "occurred_at income harus waktu transisi completion"
    );
    assert!(tx_occurred_us >= paid_us);

    let movement = movement_detail(&mut client, &order_id);
    assert_eq!(
        movement.get::<_, String>("transaction_id"),
        tx.get::<_, String>("id")
    );
    assert_eq!(movement.get::<_, String>("account_id"), fx.account_id);
    assert_eq!(movement.get::<_, String>("created_by"), fx.owner_id);
    assert_eq!(movement.get::<_, String>("direction"), "inflow");
    assert_eq!(movement.get::<_, i64>("amount"), 2 * PRODUCT_PRICE);
    assert_eq!(timestamp_us(&movement, "occurred_us"), paid_us);
    assert_eq!(
        movement.get::<_, Option<String>>("idempotency_key"),
        Some(finance::order_completion_inflow_key(&order_id))
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn completed_then_paid_records_inflow_only_and_refund_keeps_rows() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "paid-after");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);
    patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect("complete order unpaid");
    let tx_before = transaction_detail(&mut client, &order_id).get::<_, String>("id");
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    let before_us = db_now_us(&mut client);
    let paid = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        None,
        Some("paid"),
    )
    .expect("bayar order completed");
    let after_us = db_now_us(&mut client);
    assert_eq!(paid["paymentStatus"], "paid");

    let tx_after = transaction_detail(&mut client, &order_id);
    assert_eq!(tx_after.get::<_, String>("id"), tx_before);
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );
    let paid_us: i64 = client
        .query_one(
            "SELECT floor(extract(epoch FROM paid_at) * 1000000)::bigint AS paid_us
             FROM orders WHERE id = $1::text::uuid",
            &[&order_id],
        )
        .expect("baca paid_at")
        .get("paid_us");
    assert!(paid_us >= before_us && paid_us <= after_us);
    let movement = movement_detail(&mut client, &order_id);
    assert_eq!(movement.get::<_, String>("direction"), "inflow");
    assert_eq!(movement.get::<_, i64>("amount"), 2 * PRODUCT_PRICE);
    assert_eq!(timestamp_us(&movement, "occurred_us"), paid_us);

    // Transisi payment berulang tidak menambah cash movement.
    let repeated = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        None,
        Some("paid"),
    )
    .expect_err("pembayaran berulang harus ditolak");
    assert!(matches!(repeated, DomainError::InvalidTransition(_)));
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );

    // Refund belum memiliki accounting reversal: baris finansial tetap utuh.
    let refunded = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        None,
        Some("refunded"),
    )
    .expect("refund order tetap didukung");
    assert_eq!(refunded["paymentStatus"], "refunded");
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );
    assert_eq!(
        transaction_detail(&mut client, &order_id).get::<_, String>("status"),
        "posted"
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn completion_and_payment_in_same_request_record_income_and_inflow() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "complete-and-pay");
    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);

    let before_us = db_now_us(&mut client);
    let completed = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        Some("paid"),
    )
    .expect("complete dan paid dalam satu request");
    let after_us = db_now_us(&mut client);
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["paymentStatus"], "paid");

    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );
    let tx = transaction_detail(&mut client, &order_id);
    let tx_occurred_us = timestamp_us(&tx, "occurred_us");
    assert!(tx_occurred_us >= before_us && tx_occurred_us <= after_us);
    let movement = movement_detail(&mut client, &order_id);
    let paid_us: i64 = client
        .query_one(
            "SELECT floor(extract(epoch FROM paid_at) * 1000000)::bigint AS paid_us
             FROM orders WHERE id = $1::text::uuid",
            &[&order_id],
        )
        .expect("baca paid_at")
        .get("paid_us");
    assert!(paid_us >= before_us && paid_us <= after_us);
    assert_eq!(timestamp_us(&movement, "occurred_us"), paid_us);
    assert_eq!(movement.get::<_, String>("direction"), "inflow");
    assert_eq!(movement.get::<_, i64>("amount"), 2 * PRODUCT_PRICE);

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn invalid_category_rolls_back_order_completion() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "invalid-category");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, true);
    client
        .execute(
            "UPDATE financial_categories SET is_active = false WHERE id = $1::text::uuid",
            &[&fx.category_id],
        )
        .expect("nonaktifkan kategori default");

    let err = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("kategori default tidak valid harus menggagalkan completion");
    match err {
        DomainError::Conflict(message) => assert!(message.contains("Kategori")),
        other => panic!("error tidak sesuai: {other:?}"),
    }
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "paid"));
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn invalid_account_rolls_back_income_and_order_completion() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "invalid-account");

    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, true);
    client
        .execute(
            "UPDATE financial_accounts SET is_active = false WHERE id = $1::text::uuid",
            &[&fx.account_id],
        )
        .expect("nonaktifkan akun default");

    let err = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("akun default tidak valid harus menggagalkan completion");
    match err {
        DomainError::Conflict(message) => assert!(message.contains("Akun")),
        other => panic!("error tidak sesuai: {other:?}"),
    }
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "paid"));
    // Transaksi income sempat di-insert sebelum resolusi akun gagal, lalu rollback.
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn non_member_actor_and_cross_store_order_are_rejected() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx_a = setup_store(&mut client, "isolation-a");
    let fx_b = setup_store(&mut client, "isolation-b");

    let order_id = create_order(&mut client, &fx_a, 2, None);
    advance_to_shipped(&mut client, &fx_a, &order_id, true);

    // Aktor aktif tetapi bukan anggota toko A.
    let err = patch(
        &mut client,
        &fx_a.store_id,
        &fx_a.outsider_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("non-anggota ditolak");
    assert!(matches!(err, DomainError::Forbidden(_)));
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "paid"));
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx_a.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx_a.store_id),
        0
    );

    // Order milik toko A tidak dapat diubah melalui konteks toko B.
    let err = patch(
        &mut client,
        &fx_b.store_id,
        &fx_b.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("order toko lain ditolak");
    assert!(matches!(err, DomainError::NotFound(_)));
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "paid"));
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx_b.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx_b.store_id),
        0
    );

    // Payment transition pada order completed juga memerlukan membership.
    let completed_order = create_order(&mut client, &fx_a, 1, None);
    advance_to_shipped(&mut client, &fx_a, &completed_order, false);
    patch(
        &mut client,
        &fx_a.store_id,
        &fx_a.owner_id,
        &completed_order,
        Some("completed"),
        None,
    )
    .expect("complete order unpaid");
    let err = patch(
        &mut client,
        &fx_a.store_id,
        &fx_a.outsider_id,
        &completed_order,
        None,
        Some("paid"),
    )
    .expect_err("non-anggota tidak boleh mencatat pembayaran");
    assert!(matches!(err, DomainError::Forbidden(_)));
    assert_eq!(order_state(&mut client, &completed_order).1, "unpaid");
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx_a.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx_a.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx_a);
    cleanup_fixture(&mut client, &fx_b);
}

#[test]
fn zero_total_order_cannot_complete() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "zero-total");

    let order_id = create_order(&mut client, &fx, 1, Some(0));
    advance_to_shipped(&mut client, &fx, &order_id, false);
    let err = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("total 0 harus ditolak");
    match err {
        DomainError::InvalidTransition(message) => assert!(message.contains("total 0")),
        other => panic!("error tidak sesuai: {other:?}"),
    }
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "unpaid"));
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn cash_movement_failure_rolls_back_income_and_order_transition() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "movement-failure");
    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, true);

    // Fixture committed: transaksi manual dengan idempotency key yang sama
    // memaksa insert cash movement order gagal di tengah transaksi completion.
    let mut setup_tx = client
        .transaction()
        .expect("mulai transaksi fixture konflik");
    let manual_tx: String = setup_tx
        .query_one(
            "INSERT INTO financial_transactions
                (store_id, category_id, created_by, transaction_type, source_type,
                 amount, occurred_at)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                     'income', 'manual', 5000, now())
             RETURNING id::text",
            &[&fx.store_id, &fx.category_id, &fx.owner_id],
        )
        .expect("insert transaksi manual")
        .get(0);
    setup_tx
        .execute(
            "INSERT INTO financial_cash_movements
                (store_id, transaction_id, account_id, created_by, direction,
                 amount, occurred_at, idempotency_key)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                     'inflow', 5000, now(), $5)",
            &[
                &fx.store_id,
                &manual_tx,
                &fx.account_id,
                &fx.owner_id,
                &finance::order_completion_inflow_key(&order_id),
            ],
        )
        .expect("insert cash movement manual dengan key konflik");
    setup_tx.commit().expect("commit fixture konflik");

    let err = patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect_err("kegagalan cash movement harus membatalkan workflow");
    match err {
        DomainError::Conflict(message) => assert!(message.contains("Pembayaran")),
        other => panic!("error tidak sesuai: {other:?}"),
    }
    let (status, payment, _) = order_state(&mut client, &order_id);
    assert_eq!((status.as_str(), payment.as_str()), ("shipped", "paid"));
    assert_eq!(
        count_for_order(&mut client, "financial_transactions", &order_id),
        0
    );
    assert_eq!(
        count_for_store(&mut client, "financial_transactions", &fx.store_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );

    cleanup_fixture(&mut client, &fx);
}

#[derive(Debug, PartialEq, Eq)]
enum UpdateOutcome {
    Ok,
    InvalidTransition,
    Unexpected(String),
}

fn classify_update(result: Result<Value, DomainError>) -> UpdateOutcome {
    match result {
        Ok(_) => UpdateOutcome::Ok,
        Err(DomainError::InvalidTransition(_)) => UpdateOutcome::InvalidTransition,
        Err(other) => UpdateOutcome::Unexpected(format!("{other:?}")),
    }
}

fn run_concurrent_patch(
    url: &str,
    barrier: Arc<Barrier>,
    store_id: String,
    actor_id: String,
    order_id: String,
    status: Option<&'static str>,
    payment: Option<&'static str>,
) -> thread::JoinHandle<UpdateOutcome> {
    let url = url.to_owned();
    thread::spawn(move || {
        let mut client = connect_url(&url);
        barrier.wait();
        classify_update(patch(
            &mut client,
            &store_id,
            &actor_id,
            &order_id,
            status,
            payment,
        ))
    })
}

#[test]
fn concurrent_completion_produces_at_most_one_income() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "concurrent-complete");
    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);

    let barrier = Arc::new(Barrier::new(2));
    let first = run_concurrent_patch(
        &url,
        Arc::clone(&barrier),
        fx.store_id.clone(),
        fx.owner_id.clone(),
        order_id.clone(),
        Some("completed"),
        None,
    );
    let second = run_concurrent_patch(
        &url,
        barrier,
        fx.store_id.clone(),
        fx.owner_id.clone(),
        order_id.clone(),
        Some("completed"),
        None,
    );
    let outcomes = [
        first.join().expect("join completion pertama"),
        second.join().expect("join completion kedua"),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, UpdateOutcome::Ok))
            .count(),
        1,
        "outcomes: {outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, UpdateOutcome::InvalidTransition))
            .count(),
        1,
        "outcomes: {outcomes:?}"
    );
    assert_eq!(order_state(&mut client, &order_id).0, "completed");
    assert_eq!(
        count_for_order(&mut client, "financial_transactions", &order_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        0
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn concurrent_payment_produces_at_most_one_cash_movement() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "concurrent-payment");
    let order_id = create_order(&mut client, &fx, 2, None);
    advance_to_shipped(&mut client, &fx, &order_id, false);
    patch(
        &mut client,
        &fx.store_id,
        &fx.owner_id,
        &order_id,
        Some("completed"),
        None,
    )
    .expect("complete order unpaid");

    let barrier = Arc::new(Barrier::new(2));
    let first = run_concurrent_patch(
        &url,
        Arc::clone(&barrier),
        fx.store_id.clone(),
        fx.owner_id.clone(),
        order_id.clone(),
        None,
        Some("paid"),
    );
    let second = run_concurrent_patch(
        &url,
        barrier,
        fx.store_id.clone(),
        fx.owner_id.clone(),
        order_id.clone(),
        None,
        Some("paid"),
    );
    let outcomes = [
        first.join().expect("join payment pertama"),
        second.join().expect("join payment kedua"),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, UpdateOutcome::Ok))
            .count(),
        1,
        "outcomes: {outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, UpdateOutcome::InvalidTransition))
            .count(),
        1,
        "outcomes: {outcomes:?}"
    );
    assert_eq!(order_state(&mut client, &order_id).1, "paid");
    assert_eq!(
        count_for_order(&mut client, "financial_transactions", &order_id),
        1
    );
    assert_eq!(
        count_for_store(&mut client, "financial_cash_movements", &fx.store_id),
        1
    );

    cleanup_fixture(&mut client, &fx);
}

#[test]
fn migration_0009_defaults_and_idempotency_constraints_are_enforced() {
    let Some(url) = database_url() else {
        return;
    };
    let mut client = connect_url(&url);
    let fx = setup_store(&mut client, "schema");

    let ledger_applied: bool = client
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM schema_migrations
                WHERE version = '0009_financial_order_income_defaults.sql'
            )",
            &[],
        )
        .expect("cek ledger 0009")
        .get(0);
    assert!(ledger_applied, "0009 harus tercatat di schema_migrations");

    for (table, column) in [
        ("financial_categories", "is_default"),
        ("financial_accounts", "is_default"),
        ("financial_cash_movements", "idempotency_key"),
    ] {
        let exists: bool = client
            .query_one(
                "SELECT EXISTS (
                    SELECT 1 FROM information_schema.columns
                    WHERE table_schema = 'public'
                      AND table_name = $1 AND column_name = $2
                )",
                &[&table, &column],
            )
            .expect("cek kolom 0009")
            .get(0);
        assert!(exists, "kolom {table}.{column} harus ada");
    }
    for index in [
        "financial_categories_store_default_key",
        "financial_accounts_store_default_key",
        "financial_cash_movements_idempotency_key_key",
    ] {
        let exists: bool = client
            .query_one(
                "SELECT EXISTS (
                    SELECT 1 FROM pg_indexes
                    WHERE schemaname = 'public' AND indexname = $1
                )",
                &[&index],
            )
            .expect("cek index 0009")
            .get(0);
        assert!(exists, "index {index} harus ada");
    }

    let category = client
        .query_one(
            "SELECT name, transaction_type, is_system, is_active, is_default
             FROM financial_categories WHERE id = $1::text::uuid",
            &[&fx.category_id],
        )
        .expect("baca kategori default");
    assert_eq!(category.get::<_, String>("name"), "Penjualan");
    assert_eq!(category.get::<_, String>("transaction_type"), "income");
    assert!(category.get::<_, bool>("is_system"));
    assert!(category.get::<_, bool>("is_active"));
    assert!(category.get::<_, bool>("is_default"));

    let account = client
        .query_one(
            "SELECT name, account_type, is_active, is_default
             FROM financial_accounts WHERE id = $1::text::uuid",
            &[&fx.account_id],
        )
        .expect("baca akun default");
    assert_eq!(account.get::<_, String>("name"), "Kas");
    assert_eq!(account.get::<_, String>("account_type"), "cash");
    assert!(account.get::<_, bool>("is_active"));
    assert!(account.get::<_, bool>("is_default"));

    let duplicate_category = client
        .execute(
            "INSERT INTO financial_categories
                (store_id, name, transaction_type, is_default)
             VALUES ($1::text::uuid, 'Penjualan Kedua', 'income', true)",
            &[&fx.store_id],
        )
        .expect_err("dua kategori income default harus ditolak");
    assert_eq!(duplicate_category.code(), Some(&SqlState::UNIQUE_VIOLATION));
    let duplicate_account = client
        .execute(
            "INSERT INTO financial_accounts
                (store_id, name, account_type, opening_balance, opening_balance_at, is_default)
             VALUES ($1::text::uuid, 'Kas Kedua', 'cash', 0, now(), true)",
            &[&fx.store_id],
        )
        .expect_err("dua akun default harus ditolak");
    assert_eq!(duplicate_account.code(), Some(&SqlState::UNIQUE_VIOLATION));

    let manual_tx: String = client
        .query_one(
            "INSERT INTO financial_transactions
                (store_id, category_id, created_by, transaction_type, source_type,
                 amount, occurred_at)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid,
                     'income', 'manual', 1000, now())
             RETURNING id::text",
            &[&fx.store_id, &fx.category_id, &fx.owner_id],
        )
        .expect("insert transaksi manual")
        .get(0);
    let unique_key = format!("{}:key", unique_suffix("schema"));
    client
        .execute(
            "INSERT INTO financial_cash_movements
                (store_id, transaction_id, account_id, created_by, direction,
                 amount, occurred_at, idempotency_key)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                     'inflow', 1000, now(), $5)",
            &[
                &fx.store_id,
                &manual_tx,
                &fx.account_id,
                &fx.owner_id,
                &unique_key,
            ],
        )
        .expect("insert cash movement dengan idempotency key");
    let duplicate_key = client
        .execute(
            "INSERT INTO financial_cash_movements
                (store_id, transaction_id, account_id, created_by, direction,
                 amount, occurred_at, idempotency_key)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                     'inflow', 1000, now(), $5)",
            &[
                &fx.store_id,
                &manual_tx,
                &fx.account_id,
                &fx.owner_id,
                &unique_key,
            ],
        )
        .expect_err("idempotency key duplikat harus ditolak");
    assert_eq!(duplicate_key.code(), Some(&SqlState::UNIQUE_VIOLATION));

    for invalid_key in ["   ".to_owned(), "k".repeat(201)] {
        let invalid = client
            .execute(
                "INSERT INTO financial_cash_movements
                    (store_id, transaction_id, account_id, created_by, direction,
                     amount, occurred_at, idempotency_key)
                 VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                         'inflow', 1000, now(), $5)",
                &[
                    &fx.store_id,
                    &manual_tx,
                    &fx.account_id,
                    &fx.owner_id,
                    &invalid_key,
                ],
            )
            .expect_err("idempotency key tidak valid harus ditolak");
        assert_eq!(invalid.code(), Some(&SqlState::CHECK_VIOLATION));
    }

    // idempotency_key nullable: movement manual tanpa key tetap diizinkan.
    client
        .execute(
            "INSERT INTO financial_cash_movements
                (store_id, transaction_id, account_id, created_by, direction,
                 amount, occurred_at)
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid,
                     'inflow', 1000, now())",
            &[&fx.store_id, &manual_tx, &fx.account_id, &fx.owner_id],
        )
        .expect("cash movement tanpa idempotency key tetap valid");

    cleanup_fixture(&mut client, &fx);
}
