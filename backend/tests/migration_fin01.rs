//! Integration test FIN-01/FIN-01A: schema finansial (`0006_financial_schema_foundation.sql`
//! dan `0007_financial_void_cash_movement_guard.sql`).
//!
//! Dilewati di lokal bila `TEST_DATABASE_URL` tidak di-set; pada CI/wajib test
//! database env tersebut wajib tersedia. Semua data uji dibuat di dalam transaksi
//! yang di-rollback agar database test tidak terkotori.

mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use postgres::error::SqlState;
use postgres::types::ToSql;
use postgres::{Client, Transaction};
use tech_league_backend::db;

fn connect() -> Option<Client> {
    let database_url = common::optional_test_database_url("migration_fin01")?;
    Some(db::connect(&database_url).expect("koneksi ke PostgreSQL test harus berhasil"))
}

fn unique_suffix(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("fin01-{tag}-{}-{nanos}", std::process::id())
}

fn insert_store(tx: &mut Transaction<'_>, name: &str, category_id: i16) -> String {
    tx.query_one(
        "INSERT INTO stores (name, category_id) VALUES ($1, $2) RETURNING id::text",
        &[&name, &category_id],
    )
    .expect("insert store")
    .get(0)
}

fn insert_user(tx: &mut Transaction<'_>, store_id: &str, full_name: &str, email: &str) -> String {
    tx.query_one(
        "INSERT INTO users (store_id, full_name, email, password_hash)
         VALUES ($1::text::uuid, $2, $3, 'test-hash')
         RETURNING id::text",
        &[&store_id, &full_name, &email],
    )
    .expect("insert user")
    .get(0)
}

fn add_member(tx: &mut Transaction<'_>, user_id: &str, store_id: &str, role: &str) {
    tx.execute(
        "INSERT INTO store_members (user_id, store_id, role) VALUES ($1::text::uuid, $2::text::uuid, $3)",
        &[&user_id, &store_id, &role],
    )
    .expect("insert store member");
}

fn insert_category(
    tx: &mut Transaction<'_>,
    store_id: &str,
    name: &str,
    transaction_type: &str,
    expense_type: Option<&str>,
) -> Result<String, postgres::Error> {
    tx.query_one(
        "INSERT INTO financial_categories (store_id, name, transaction_type, expense_type)
         VALUES ($1::text::uuid, $2, $3, $4)
         RETURNING id::text",
        &[&store_id, &name, &transaction_type, &expense_type],
    )
    .map(|row| row.get(0))
}

fn insert_account(
    tx: &mut Transaction<'_>,
    store_id: &str,
    name: &str,
    account_type: &str,
    opening_balance: i64,
) -> String {
    tx.query_one(
        "INSERT INTO financial_accounts
            (store_id, name, account_type, opening_balance, opening_balance_at)
         VALUES ($1::text::uuid, $2, $3, $4, now())
         RETURNING id::text",
        &[&store_id, &name, &account_type, &opening_balance],
    )
    .expect("insert financial account")
    .get(0)
}

fn insert_order(tx: &mut Transaction<'_>, store_id: &str, order_number: &str) -> String {
    tx.query_one(
        "INSERT INTO orders (store_id, order_number, customer_name, total_amount)
         VALUES ($1::text::uuid, $2, 'Pelanggan Uji', 150000)
         RETURNING id::text",
        &[&store_id, &order_number],
    )
    .expect("insert order")
    .get(0)
}

fn insert_manual_transaction(
    tx: &mut Transaction<'_>,
    store_id: &str,
    category_id: &str,
    transaction_type: &str,
    expense_type: Option<&str>,
    created_by: &str,
    amount: i64,
) -> Result<String, postgres::Error> {
    tx.query_one(
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             amount, occurred_at, expense_type)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4, 'manual', $5, now(), $6)
         RETURNING id::text",
        &[
            &store_id,
            &category_id,
            &created_by,
            &transaction_type,
            &amount,
            &expense_type,
        ],
    )
    .map(|row| row.get(0))
}

fn insert_order_completion(
    tx: &mut Transaction<'_>,
    store_id: &str,
    category_id: &str,
    created_by: &str,
    order_id: &str,
    amount: i64,
) -> Result<String, postgres::Error> {
    tx.query_one(
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             order_id, amount, occurred_at)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, 'income', 'order_completion',
                 $4::text::uuid, $5, now())
         RETURNING id::text",
        &[&store_id, &category_id, &created_by, &order_id, &amount],
    )
    .map(|row| row.get(0))
}

struct CashMovement<'a> {
    store_id: &'a str,
    transaction_id: &'a str,
    account_id: &'a str,
    created_by: &'a str,
    direction: &'a str,
    amount: i64,
    reversal_of_id: Option<&'a str>,
}

fn insert_cash_movement(
    tx: &mut Transaction<'_>,
    movement: &CashMovement<'_>,
) -> Result<String, postgres::Error> {
    tx.query_one(
        "INSERT INTO financial_cash_movements
            (store_id, transaction_id, account_id, created_by, direction,
             amount, occurred_at, reversal_of_id)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::uuid, $5, $6, now(), $7::text::uuid)
         RETURNING id::text",
        &[
            &movement.store_id,
            &movement.transaction_id,
            &movement.account_id,
            &movement.created_by,
            &movement.direction,
            &movement.amount,
            &movement.reversal_of_id,
        ],
    )
    .map(|row| row.get(0))
}

struct Fixture {
    store_a: String,
    store_b: String,
    owner_a: String,
    staff_a: String,
    owner_b: String,
    income_category_a: String,
    expense_fixed_category_a: String,
    expense_variable_category_a: String,
    income_category_b: String,
    account_a: String,
    account_b: String,
    order_a: String,
    order_b: String,
}

fn fixture(tx: &mut Transaction<'_>, tag: &str) -> Fixture {
    let suffix = unique_suffix(tag);
    let category_id: i16 = tx
        .query_one("SELECT id FROM store_categories ORDER BY id LIMIT 1", &[])
        .expect("seed store_categories harus tersedia")
        .get(0);

    let store_a = insert_store(tx, &format!("Toko A {suffix}"), category_id);
    let store_b = insert_store(tx, &format!("Toko B {suffix}"), category_id);

    let owner_a = insert_user(
        tx,
        &store_a,
        "Owner A",
        &format!("owner-a-{suffix}@example.test"),
    );
    let staff_a = insert_user(
        tx,
        &store_a,
        "Staff A",
        &format!("staff-a-{suffix}@example.test"),
    );
    let owner_b = insert_user(
        tx,
        &store_b,
        "Owner B",
        &format!("owner-b-{suffix}@example.test"),
    );

    add_member(tx, &owner_a, &store_a, "owner");
    add_member(tx, &staff_a, &store_a, "staff");
    add_member(tx, &owner_b, &store_b, "owner");

    let income_category_a =
        insert_category(tx, &store_a, "Penjualan", "income", None).expect("kategori income A");
    let expense_fixed_category_a = insert_category(tx, &store_a, "Sewa", "expense", Some("fixed"))
        .expect("kategori expense fixed A");
    let expense_variable_category_a =
        insert_category(tx, &store_a, "Bahan Baku", "expense", Some("variable"))
            .expect("kategori expense variable A");
    let income_category_b =
        insert_category(tx, &store_b, "Penjualan B", "income", None).expect("kategori income B");

    let account_a = insert_account(tx, &store_a, "Kas Toko A", "cash", 100_000);
    let account_b = insert_account(tx, &store_b, "Bank Toko B", "bank", 0);

    let order_stamp = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    );
    let order_a = insert_order(tx, &store_a, &format!("INV-A-{order_stamp}"));
    let order_b = insert_order(tx, &store_b, &format!("INV-B-{order_stamp}"));

    Fixture {
        store_a,
        store_b,
        owner_a,
        staff_a,
        owner_b,
        income_category_a,
        expense_fixed_category_a,
        expense_variable_category_a,
        income_category_b,
        account_a,
        account_b,
        order_a,
        order_b,
    }
}

fn expect_sql_error<F>(tx: &mut Transaction<'_>, label: &str, expected: &SqlState, operation: F)
where
    F: FnOnce(&mut Transaction<'_>) -> Result<String, postgres::Error>,
{
    tx.batch_execute("SAVEPOINT fin01_expect")
        .expect("buat savepoint");
    match operation(tx) {
        Ok(value) => {
            tx.batch_execute("ROLLBACK TO SAVEPOINT fin01_expect; RELEASE SAVEPOINT fin01_expect")
                .expect("bersihkan savepoint");
            panic!("{label}: query seharusnya gagal, tetapi berhasil (nilai={value})");
        }
        Err(err) => {
            let code_matches = err.code() == Some(expected);
            let detail = err.to_string();
            tx.batch_execute("ROLLBACK TO SAVEPOINT fin01_expect; RELEASE SAVEPOINT fin01_expect")
                .expect("rollback savepoint");
            assert!(
                code_matches,
                "{label}: SQLSTATE tidak sesuai (diharapkan {expected:?}): {detail}"
            );
        }
    }
}

fn expect_raw_sql_error(
    tx: &mut Transaction<'_>,
    label: &str,
    expected: &SqlState,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) {
    expect_sql_error(tx, label, expected, |tx| {
        tx.query_one(sql, params).map(|row| row.get(0))
    });
}

fn expect_raw_execute_error(
    tx: &mut Transaction<'_>,
    label: &str,
    expected: &SqlState,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) {
    expect_sql_error(tx, label, expected, |tx| {
        tx.execute(sql, params).map(|_| String::new())
    });
}

#[test]
fn financial_schema_tables_columns_and_indexes_exist() {
    let Some(mut client) = connect() else {
        return;
    };

    for version in [
        "0006_financial_schema_foundation.sql",
        "0007_financial_void_cash_movement_guard.sql",
    ] {
        let migration_applied: bool = client
            .query_one(
                "SELECT EXISTS (
                    SELECT 1 FROM schema_migrations WHERE version = $1
                )",
                &[&version],
            )
            .expect("cek ledger migrasi")
            .get(0);
        assert!(
            migration_applied,
            "{version} harus tercatat di schema_migrations"
        );
    }

    for table in [
        "financial_categories",
        "financial_accounts",
        "financial_transactions",
        "financial_cash_movements",
    ] {
        let exists: bool = client
            .query_one("SELECT to_regclass('public.' || $1) IS NOT NULL", &[&table])
            .expect("cek tabel finansial")
            .get(0);
        assert!(exists, "tabel {table} harus ada");
    }

    let column_type = |client: &mut Client, table: &str, column: &str| -> String {
        client
            .query_one(
                "SELECT udt_name FROM information_schema.columns
                 WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2",
                &[&table, &column],
            )
            .unwrap_or_else(|_| panic!("kolom {table}.{column} harus ada"))
            .get(0)
    };

    assert_eq!(
        column_type(&mut client, "financial_categories", "store_id"),
        "uuid"
    );
    assert_eq!(
        column_type(&mut client, "financial_accounts", "opening_balance"),
        "int8"
    );
    assert_eq!(
        column_type(&mut client, "financial_accounts", "opening_balance_at"),
        "timestamptz"
    );
    assert_eq!(
        column_type(&mut client, "financial_transactions", "amount"),
        "int8"
    );
    assert_eq!(
        column_type(&mut client, "financial_transactions", "due_date"),
        "date"
    );
    assert_eq!(
        column_type(&mut client, "financial_transactions", "occurred_at"),
        "timestamptz"
    );
    assert_eq!(
        column_type(&mut client, "financial_cash_movements", "amount"),
        "int8"
    );
    assert_eq!(
        column_type(&mut client, "financial_cash_movements", "occurred_at"),
        "timestamptz"
    );

    let float_columns: i64 = client
        .query_one(
            "SELECT count(*)::bigint FROM information_schema.columns
             WHERE table_schema = 'public'
               AND table_name IN (
                   'financial_categories', 'financial_accounts',
                   'financial_transactions', 'financial_cash_movements'
               )
               AND data_type IN ('real', 'double precision', 'numeric')",
            &[],
        )
        .expect("cek kolom floating point")
        .get(0);
    assert_eq!(
        float_columns, 0,
        "nominal tidak boleh memakai floating point"
    );

    for (index_name, predicate) in [
        (
            "financial_transactions_order_completion_order_key",
            "order_completion",
        ),
        ("financial_cash_movements_reversal_of_key", "reversal_of_id"),
    ] {
        let definition: String = client
            .query_one(
                "SELECT indexdef FROM pg_indexes
                 WHERE schemaname = 'public' AND indexname = $1",
                &[&index_name],
            )
            .unwrap_or_else(|_| panic!("index {index_name} harus ada"))
            .get(0);
        assert!(
            definition.contains("UNIQUE") && definition.contains("WHERE"),
            "index {index_name} harus unique partial: {definition}"
        );
        assert!(
            definition.contains(predicate),
            "index {index_name} harus memakai predikat {predicate}: {definition}"
        );
    }

    let trigger_count: i64 = client
        .query_one(
            "SELECT count(*)::bigint FROM pg_trigger
             WHERE NOT tgisinternal AND tgname IN (
                 'financial_categories_set_updated_at',
                 'financial_accounts_set_updated_at',
                 'financial_transactions_set_updated_at',
                 'financial_transactions_integrity',
                 'financial_cash_movements_integrity'
             )",
            &[],
        )
        .expect("cek trigger finansial")
        .get(0);
    assert_eq!(trigger_count, 5, "trigger finansial harus terbentuk");
}

#[test]
fn valid_income_and_expense_transactions_insert() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "valid");

    let income_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        250_000,
    )
    .expect("income manual valid");
    let fixed_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.expense_fixed_category_a,
        "expense",
        Some("fixed"),
        &fx.owner_a,
        80_000,
    )
    .expect("expense fixed manual valid");
    let variable_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.expense_variable_category_a,
        "expense",
        Some("variable"),
        &fx.staff_a,
        45_000,
    )
    .expect("expense variable manual valid");

    let stored: Vec<(String, Option<String>, i64, String)> = tx
        .query(
            "SELECT transaction_type, expense_type, amount, status
             FROM financial_transactions
             WHERE id IN ($1::text::uuid, $2::text::uuid, $3::text::uuid)",
            &[&income_id, &fixed_id, &variable_id],
        )
        .expect("baca transaksi tersimpan")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(stored.len(), 3);
    assert!(
        stored
            .iter()
            .any(|(ty, expense, amount, status)| ty == "income"
                && expense.is_none()
                && *amount == 250_000
                && status == "posted")
    );
    assert!(
        stored
            .iter()
            .any(|(ty, expense, amount, status)| ty == "expense"
                && expense.as_deref() == Some("fixed")
                && *amount == 80_000
                && status == "posted")
    );
    assert!(
        stored
            .iter()
            .any(|(ty, expense, amount, status)| ty == "expense"
                && expense.as_deref() == Some("variable")
                && *amount == 45_000
                && status == "posted")
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn invalid_amounts_and_classifications_are_rejected() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "invalid");

    expect_sql_error(
        &mut tx,
        "nominal transaksi nol",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                "income",
                None,
                &fx.owner_a,
                0,
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "nominal transaksi negatif",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                "income",
                None,
                &fx.owner_a,
                -10_000,
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "income dengan expense_type",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                "income",
                Some("fixed"),
                &fx.owner_a,
                50_000,
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "expense tanpa expense_type",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.expense_fixed_category_a,
                "expense",
                None,
                &fx.owner_a,
                50_000,
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "expense_type transaksi beda dengan kategori",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.expense_fixed_category_a,
                "expense",
                Some("variable"),
                &fx.owner_a,
                50_000,
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "income memakai kategori expense",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.expense_fixed_category_a,
                "income",
                None,
                &fx.owner_a,
                50_000,
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "kategori income dengan expense_type",
        &SqlState::CHECK_VIOLATION,
        |tx| insert_category(tx, &fx.store_a, "Income Salah", "income", Some("fixed")),
    );
    expect_sql_error(
        &mut tx,
        "kategori expense tanpa expense_type",
        &SqlState::CHECK_VIOLATION,
        |tx| insert_category(tx, &fx.store_a, "Expense Salah", "expense", None),
    );
    expect_sql_error(
        &mut tx,
        "transaction_type tidak dikenal",
        &SqlState::CHECK_VIOLATION,
        |tx| insert_category(tx, &fx.store_a, "Transfer", "transfer", None),
    );
    expect_sql_error(
        &mut tx,
        "expense_type tidak dikenal",
        &SqlState::CHECK_VIOLATION,
        |tx| insert_category(tx, &fx.store_a, "Expense Lain", "expense", Some("other")),
    );
    expect_sql_error(
        &mut tx,
        "nama kategori kosong",
        &SqlState::CHECK_VIOLATION,
        |tx| insert_category(tx, &fx.store_a, "   ", "income", None),
    );

    expect_sql_error(
        &mut tx,
        "opening_balance negatif",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            tx.query_one(
                "INSERT INTO financial_accounts
                    (store_id, name, account_type, opening_balance, opening_balance_at)
                 VALUES ($1::text::uuid, 'Kas Negatif', 'cash', -1, now())
                 RETURNING id::text",
                &[&fx.store_a],
            )
            .map(|row| row.get(0))
        },
    );
    expect_sql_error(
        &mut tx,
        "account_type tidak dikenal",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            tx.query_one(
                "INSERT INTO financial_accounts
                    (store_id, name, account_type, opening_balance, opening_balance_at)
                 VALUES ($1::text::uuid, 'Akun Lain', 'credit', 0, now())
                 RETURNING id::text",
                &[&fx.store_a],
            )
            .map(|row| row.get(0))
        },
    );
    expect_sql_error(
        &mut tx,
        "nama akun kosong",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            tx.query_one(
                "INSERT INTO financial_accounts
                    (store_id, name, account_type, opening_balance, opening_balance_at)
                 VALUES ($1::text::uuid, ' ', 'cash', 0, now())
                 RETURNING id::text",
                &[&fx.store_a],
            )
            .map(|row| row.get(0))
        },
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn cross_store_relations_and_non_member_actors_are_rejected() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "cross-store");

    expect_sql_error(
        &mut tx,
        "kategori lintas toko",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.income_category_b,
                "income",
                None,
                &fx.owner_a,
                10_000,
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "kategori store A dipakai transaksi store B",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_b,
                &fx.expense_fixed_category_a,
                "expense",
                Some("fixed"),
                &fx.owner_b,
                10_000,
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "order lintas toko untuk order_completion",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_order_completion(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                &fx.owner_a,
                &fx.order_b,
                150_000,
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "pembuat transaksi bukan anggota toko",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_manual_transaction(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                "income",
                None,
                &fx.owner_b,
                10_000,
            )
        },
    );

    let transaction_a = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        100_000,
    )
    .expect("transaksi valid store A");
    let transaction_b = insert_manual_transaction(
        &mut tx,
        &fx.store_b,
        &fx.income_category_b,
        "income",
        None,
        &fx.owner_b,
        60_000,
    )
    .expect("transaksi valid store B");

    expect_sql_error(
        &mut tx,
        "akun lintas toko pada cash movement",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_a,
                    account_id: &fx.account_b,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 100_000,
                    reversal_of_id: None,
                },
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "transaksi lintas toko pada cash movement",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_b,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 60_000,
                    reversal_of_id: None,
                },
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "pembuat cash movement bukan anggota toko",
        &SqlState::FOREIGN_KEY_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_a,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_b,
                    direction: "inflow",
                    amount: 100_000,
                    reversal_of_id: None,
                },
            )
        },
    );

    let movement_b = insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_b,
            transaction_id: &transaction_b,
            account_id: &fx.account_b,
            created_by: &fx.owner_b,
            direction: "inflow",
            amount: 60_000,
            reversal_of_id: None,
        },
    )
    .expect("cash movement valid store B");
    expect_sql_error(
        &mut tx,
        "reversal lintas toko",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_a,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 60_000,
                    reversal_of_id: Some(&movement_b),
                },
            )
        },
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn order_completion_is_unique_per_order_and_source_rules_hold() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "order-completion");

    let completion_id = insert_order_completion(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        &fx.owner_a,
        &fx.order_a,
        150_000,
    )
    .expect("order_completion valid");
    let completion_row = tx
        .query_one(
            "SELECT transaction_type, source_type, expense_type
             FROM financial_transactions WHERE id = $1::text::uuid",
            &[&completion_id],
        )
        .expect("baca order_completion");
    let stored: (String, String, Option<String>) = (
        completion_row.get(0),
        completion_row.get(1),
        completion_row.get(2),
    );
    assert_eq!(stored.0, "income");
    assert_eq!(stored.1, "order_completion");
    assert_eq!(stored.2, None);

    expect_sql_error(
        &mut tx,
        "duplikasi order_completion untuk order yang sama",
        &SqlState::UNIQUE_VIOLATION,
        |tx| {
            insert_order_completion(
                tx,
                &fx.store_a,
                &fx.income_category_a,
                &fx.owner_a,
                &fx.order_a,
                150_000,
            )
        },
    );

    insert_order_completion(
        &mut tx,
        &fx.store_b,
        &fx.income_category_b,
        &fx.owner_b,
        &fx.order_b,
        90_000,
    )
    .expect("order_completion order lain tetap valid");

    expect_raw_sql_error(
        &mut tx,
        "manual dengan order_id",
        &SqlState::CHECK_VIOLATION,
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             order_id, amount, occurred_at)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, 'income', 'manual', $4::text::uuid, 1000, now())
         RETURNING id::text",
        &[&fx.store_a, &fx.income_category_a, &fx.owner_a, &fx.order_a],
    );
    expect_raw_sql_error(
        &mut tx,
        "order_completion tanpa order_id",
        &SqlState::CHECK_VIOLATION,
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             amount, occurred_at)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, 'income', 'order_completion', 1000, now())
         RETURNING id::text",
        &[&fx.store_a, &fx.income_category_a, &fx.owner_a],
    );
    expect_raw_sql_error(
        &mut tx,
        "order_completion bertipe expense",
        &SqlState::CHECK_VIOLATION,
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             order_id, amount, occurred_at, expense_type)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, 'expense', 'order_completion',
                 $4::text::uuid, 1000, now(), 'fixed')
         RETURNING id::text",
        &[
            &fx.store_a,
            &fx.expense_fixed_category_a,
            &fx.owner_a,
            &fx.order_a,
        ],
    );
    expect_raw_sql_error(
        &mut tx,
        "source_type tidak dikenal",
        &SqlState::CHECK_VIOLATION,
        "INSERT INTO financial_transactions
            (store_id, category_id, created_by, transaction_type, source_type,
             amount, occurred_at)
         VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, 'income', 'other', 1000, now())
         RETURNING id::text",
        &[&fx.store_a, &fx.income_category_a, &fx.owner_a],
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn cash_movements_support_partial_payments_and_reversal_rules() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "cash");
    let account_a_second = insert_account(&mut tx, &fx.store_a, "Kas Kedua", "cash", 0);

    let income_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        100_000,
    )
    .expect("transaksi income");

    let first_movement = insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_a,
            transaction_id: &income_id,
            account_id: &fx.account_a,
            created_by: &fx.owner_a,
            direction: "inflow",
            amount: 40_000,
            reversal_of_id: None,
        },
    )
    .expect("pembayaran sebagian pertama");
    let second_movement = insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_a,
            transaction_id: &income_id,
            account_id: &fx.account_a,
            created_by: &fx.staff_a,
            direction: "inflow",
            amount: 60_000,
            reversal_of_id: None,
        },
    )
    .expect("pembayaran sebagian kedua");

    let totals_row = tx
        .query_one(
            "SELECT count(*)::bigint, sum(amount)::bigint
             FROM financial_cash_movements
             WHERE transaction_id = $1::text::uuid",
            &[&income_id],
        )
        .expect("rekap cash movement");
    let (count, total): (i64, Option<i64>) = (totals_row.get(0), totals_row.get(1));
    assert_eq!(count, 2, "satu transaksi harus mendukung banyak movement");
    assert_eq!(total, Some(100_000));

    let reversal_id = insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_a,
            transaction_id: &income_id,
            account_id: &fx.account_a,
            created_by: &fx.owner_a,
            direction: "outflow",
            amount: 40_000,
            reversal_of_id: Some(&first_movement),
        },
    )
    .expect("reversal movement asal valid");

    let original_row = tx
        .query_one(
            "SELECT direction, amount FROM financial_cash_movements WHERE id = $1::text::uuid",
            &[&first_movement],
        )
        .expect("movement asal tetap ada");
    let original_still_there: (String, i64) = (original_row.get(0), original_row.get(1));
    assert_eq!(original_still_there.0, "inflow");
    assert_eq!(original_still_there.1, 40_000);
    let reversal_ref: Option<String> = tx
        .query_one(
            "SELECT reversal_of_id::text FROM financial_cash_movements WHERE id = $1::text::uuid",
            &[&reversal_id],
        )
        .expect("baca reversal")
        .get(0);
    assert_eq!(reversal_ref.as_deref(), Some(first_movement.as_str()));

    expect_sql_error(
        &mut tx,
        "reversal duplikat movement asal",
        &SqlState::UNIQUE_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 40_000,
                    reversal_of_id: Some(&first_movement),
                },
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "nominal reversal berbeda",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 30_000,
                    reversal_of_id: Some(&second_movement),
                },
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "arah reversal sama dengan movement asal",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 60_000,
                    reversal_of_id: Some(&second_movement),
                },
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "akun reversal berbeda",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &account_a_second,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 60_000,
                    reversal_of_id: Some(&second_movement),
                },
            )
        },
    );

    let second_income = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        60_000,
    )
    .expect("transaksi income kedua");
    expect_sql_error(
        &mut tx,
        "transaksi reversal berbeda",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &second_income,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 60_000,
                    reversal_of_id: Some(&second_movement),
                },
            )
        },
    );

    expect_sql_error(
        &mut tx,
        "cash movement normal income keluar",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 10_000,
                    reversal_of_id: None,
                },
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "nominal cash movement nol",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &income_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 0,
                    reversal_of_id: None,
                },
            )
        },
    );

    let expense_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.expense_fixed_category_a,
        "expense",
        Some("fixed"),
        &fx.owner_a,
        50_000,
    )
    .expect("transaksi expense");
    insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_a,
            transaction_id: &expense_id,
            account_id: &fx.account_a,
            created_by: &fx.owner_a,
            direction: "outflow",
            amount: 50_000,
            reversal_of_id: None,
        },
    )
    .expect("cash movement expense keluar valid");
    expect_sql_error(
        &mut tx,
        "cash movement normal expense masuk",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &expense_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 10_000,
                    reversal_of_id: None,
                },
            )
        },
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn void_transaction_requires_consistent_cancellation_fields() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "void");
    let transaction_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        75_000,
    )
    .expect("transaksi posted valid");

    expect_raw_execute_error(
        &mut tx,
        "posted dengan void_reason",
        &SqlState::CHECK_VIOLATION,
        "UPDATE financial_transactions SET void_reason = 'tidak valid' WHERE id = $1::text::uuid",
        &[&transaction_id],
    );
    expect_raw_execute_error(
        &mut tx,
        "void tanpa informasi pembatalan",
        &SqlState::CHECK_VIOLATION,
        "UPDATE financial_transactions SET status = 'void' WHERE id = $1::text::uuid",
        &[&transaction_id],
    );
    expect_raw_execute_error(
        &mut tx,
        "void dengan void_reason kosong",
        &SqlState::CHECK_VIOLATION,
        "UPDATE financial_transactions
         SET status = 'void', voided_at = now(), voided_by = $2::text::uuid, void_reason = '   '
         WHERE id = $1::text::uuid",
        &[&transaction_id, &fx.owner_a],
    );

    tx.execute(
        "UPDATE financial_transactions
         SET status = 'void', voided_at = now(), voided_by = $2::text::uuid,
             void_reason = 'Salah input'
         WHERE id = $1::text::uuid",
        &[&transaction_id, &fx.staff_a],
    )
    .expect("void valid");

    let voided_row = tx
        .query_one(
            "SELECT status, voided_by::text, void_reason
             FROM financial_transactions WHERE id = $1::text::uuid",
            &[&transaction_id],
        )
        .expect("baca transaksi void");
    let (status, voided_by, reason): (String, Option<String>, Option<String>) =
        (voided_row.get(0), voided_row.get(1), voided_row.get(2));
    assert_eq!(status, "void");
    assert_eq!(voided_by.as_deref(), Some(fx.staff_a.as_str()));
    assert_eq!(reason.as_deref(), Some("Salah input"));

    expect_raw_execute_error(
        &mut tx,
        "voided_by bukan anggota toko",
        &SqlState::FOREIGN_KEY_VIOLATION,
        "UPDATE financial_transactions SET voided_by = $2::text::uuid WHERE id = $1::text::uuid",
        &[&transaction_id, &fx.owner_b],
    );

    tx.rollback().expect("rollback fixture");
}

#[test]
fn void_transaction_rejects_new_cash_movements() {
    let Some(mut client) = connect() else {
        return;
    };
    let mut tx = client.transaction().expect("mulai transaksi");
    let fx = fixture(&mut tx, "void-cash-guard");

    let transaction_id = insert_manual_transaction(
        &mut tx,
        &fx.store_a,
        &fx.income_category_a,
        "income",
        None,
        &fx.owner_a,
        100_000,
    )
    .expect("transaksi income posted valid");
    let historical_movement = insert_cash_movement(
        &mut tx,
        &CashMovement {
            store_id: &fx.store_a,
            transaction_id: &transaction_id,
            account_id: &fx.account_a,
            created_by: &fx.owner_a,
            direction: "inflow",
            amount: 40_000,
            reversal_of_id: None,
        },
    )
    .expect("cash movement historis sebelum void");

    tx.execute(
        "UPDATE financial_transactions
         SET status = 'void', voided_at = now(), voided_by = $2::text::uuid,
             void_reason = 'Salah input'
         WHERE id = $1::text::uuid",
        &[&transaction_id, &fx.owner_a],
    )
    .expect("void transaksi valid");

    expect_sql_error(
        &mut tx,
        "cash movement baru pada transaksi void",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "inflow",
                    amount: 10_000,
                    reversal_of_id: None,
                },
            )
        },
    );
    expect_sql_error(
        &mut tx,
        "reversal movement historis pada transaksi void",
        &SqlState::CHECK_VIOLATION,
        |tx| {
            insert_cash_movement(
                tx,
                &CashMovement {
                    store_id: &fx.store_a,
                    transaction_id: &transaction_id,
                    account_id: &fx.account_a,
                    created_by: &fx.owner_a,
                    direction: "outflow",
                    amount: 40_000,
                    reversal_of_id: Some(&historical_movement),
                },
            )
        },
    );

    let historical_row = tx
        .query_one(
            "SELECT direction, amount FROM financial_cash_movements WHERE id = $1::text::uuid",
            &[&historical_movement],
        )
        .expect("movement historis tetap ada");
    let (direction, amount): (String, i64) = (historical_row.get(0), historical_row.get(1));
    assert_eq!(direction, "inflow");
    assert_eq!(amount, 40_000);
    let movement_count: i64 = tx
        .query_one(
            "SELECT count(*)::bigint FROM financial_cash_movements
             WHERE transaction_id = $1::text::uuid",
            &[&transaction_id],
        )
        .expect("hitung movement transaksi void")
        .get(0);
    assert_eq!(
        movement_count, 1,
        "transaksi void tidak boleh menerima movement baru"
    );

    tx.rollback().expect("rollback fixture");
}
