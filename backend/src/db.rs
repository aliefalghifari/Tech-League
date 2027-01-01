//! Koneksi, pool, TLS, migrasi, dan verifikasi kesiapan skema PostgreSQL.

use std::fmt;
use std::fs;
use std::path::Path;
use std::time::Duration;

use native_tls::{Certificate, TlsConnector};
use postgres::Client;
use postgres_native_tls::MakeTlsConnector;

pub mod migrations;
pub mod pool;
pub mod sqlx_pool;

pub use pool::{PgPool, PoolConfig, PooledClient};

/// Tabel yang harus ada setelah migrasi awal diterapkan.
pub const CORE_TABLES: [&str; 13] = [
    "store_categories",
    "stores",
    "users",
    "user_sessions",
    "products",
    "inventory",
    "stock_movements",
    "orders",
    "order_items",
    "qc_sops",
    "qc_sop_items",
    "qc_inspections",
    "qc_inspection_checks",
];

/// Kode kategori toko minimum hasil seed `0002_seed_store_categories.sql`.
pub const CATEGORY_CODES: [&str; 6] = [
    "fashion",
    "elektronik",
    "makanan-minuman",
    "kecantikan",
    "rumah-tangga",
    "lainnya",
];

pub const MIN_CATEGORIES: i64 = 6;

/// Kolom kritis yang diverifikasi agar skema parsial/versi salah tidak lolos.
pub const REQUIRED_COLUMNS: [(&str, &str); 42] = [
    ("stores", "id"),
    ("stores", "category_id"),
    ("users", "store_id"),
    ("users", "full_name"),
    ("users", "email"),
    ("users", "password_hash"),
    ("users", "platform_role"),
    ("users", "is_active"),
    ("users", "timezone"),
    ("store_members", "id"),
    ("store_members", "user_id"),
    ("store_members", "store_id"),
    ("store_members", "role"),
    ("store_members", "created_at"),
    ("store_members", "updated_at"),
    ("user_sessions", "user_id"),
    ("user_sessions", "token_hash"),
    ("user_sessions", "expires_at"),
    ("products", "store_id"),
    ("products", "sku"),
    ("inventory", "product_id"),
    ("inventory", "reorder_level"),
    ("stock_movements", "product_id"),
    ("stock_movements", "reference_type"),
    ("orders", "store_id"),
    ("orders", "order_number"),
    ("orders", "payment_status"),
    ("orders", "payment_account_id"),
    ("order_items", "order_id"),
    ("order_items", "product_id"),
    ("qc_sops", "store_id"),
    ("qc_sops", "product_id"),
    ("qc_inspections", "order_item_id"),
    ("qc_inspections", "previous_inspection_id"),
    ("qc_inspection_checks", "passed"),
    ("refresh_sessions", "user_id"),
    ("refresh_sessions", "token_hash"),
    ("refresh_sessions", "expires_at"),
    ("order_financial_corrections", "id"),
    ("order_financial_corrections", "order_id"),
    ("order_financial_correction_items", "order_item_id"),
    ("order_financial_cash_adjustments", "account_id"),
];

#[derive(Debug)]
pub enum DbError {
    Connect(postgres::Error),
    Query(postgres::Error),
    Config(String),
    Tls(String),
    PoolTimeout,
    PoolClosed,
    Migration(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(err) => write!(f, "gagal terhubung ke PostgreSQL: {err}"),
            Self::Query(err) => write!(f, "query PostgreSQL gagal: {err}"),
            Self::Config(detail) => write!(f, "konfigurasi database tidak valid: {detail}"),
            Self::Tls(detail) => write!(f, "konfigurasi TLS database gagal: {detail}"),
            Self::PoolTimeout => write!(f, "waktu tunggu koneksi database habis"),
            Self::PoolClosed => write!(f, "koneksi database sudah tidak tersedia"),
            Self::Migration(detail) => write!(f, "migrasi database gagal: {detail}"),
        }
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(err) | Self::Query(err) => Some(err),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaStatus {
    pub tables_found: i64,
    pub tables_expected: i64,
    pub categories: i64,
    pub category_codes_found: i64,
    pub columns_found: i64,
    pub columns_expected: i64,
    pub migrations_applied: i64,
    pub migrations_expected: i64,
}

impl SchemaStatus {
    pub fn is_ready(&self) -> bool {
        self.tables_found == self.tables_expected
            && self.categories >= MIN_CATEGORIES
            && self.category_codes_found == CATEGORY_CODES.len() as i64
            && self.columns_found == self.columns_expected
            && self.migrations_applied == self.migrations_expected
    }

    pub fn summary(&self) -> String {
        format!(
            "{}/{} tabel inti, {} kategori ({} kode wajib), {}/{} kolom kritis, {}/{} migrasi",
            self.tables_found,
            self.tables_expected,
            self.categories,
            self.category_codes_found,
            self.columns_found,
            self.columns_expected,
            self.migrations_applied,
            self.migrations_expected
        )
    }
}

fn make_tls(root_cert: Option<&Path>) -> Result<MakeTlsConnector, DbError> {
    let mut builder = TlsConnector::builder();
    if let Some(path) = root_cert {
        let bytes = fs::read(path).map_err(|err| {
            DbError::Tls(format!(
                "gagal membaca sertifikat CA {}: {err}",
                path.display()
            ))
        })?;
        let cert = Certificate::from_pem(&bytes)
            .map_err(|err| DbError::Tls(format!("sertifikat CA tidak valid: {err}")))?;
        builder.add_root_certificate(cert);
    }
    let connector = builder
        .build()
        .map_err(|err| DbError::Tls(format!("gagal membuat TLS connector: {err}")))?;
    Ok(MakeTlsConnector::new(connector))
}

/// Buka satu koneksi sinkron ke PostgreSQL dengan dukungan TLS (sslmode di URL).
pub fn connect_with_tls(database_url: &str, root_cert: Option<&Path>) -> Result<Client, DbError> {
    let tls = make_tls(root_cert)?;
    let mut config: postgres::Config = database_url
        .parse()
        .map_err(|_| DbError::Config("DATABASE_URL tidak valid".to_owned()))?;
    config.connect_timeout(Duration::from_secs(10));
    config.connect(tls).map_err(DbError::Connect)
}

/// Buka satu koneksi sinkron ke PostgreSQL tanpa konfigurasi CA tambahan.
pub fn connect(database_url: &str) -> Result<Client, DbError> {
    connect_with_tls(database_url, None)
}

/// Pastikan tabel inti, kolom kritis, seed kategori, dan migration ledger sudah siap.
pub fn verify_schema(client: &mut Client) -> Result<SchemaStatus, DbError> {
    let expected_tables: Vec<String> = CORE_TABLES.iter().map(|name| (*name).to_owned()).collect();
    let inspection = client
        .query_one(
            "SELECT
                count(*) FILTER (WHERE tablename = ANY($1))::bigint AS tables_found,
                coalesce(bool_or(tablename = 'store_categories'), false) AS has_categories,
                coalesce(bool_or(tablename = 'schema_migrations'), false) AS has_migrations
             FROM pg_tables
             WHERE schemaname = 'public'",
            &[&expected_tables],
        )
        .map_err(DbError::Query)?;

    let tables_found: i64 = inspection.try_get("tables_found").map_err(DbError::Query)?;
    let has_categories: bool = inspection
        .try_get("has_categories")
        .map_err(DbError::Query)?;
    let has_migrations: bool = inspection
        .try_get("has_migrations")
        .map_err(DbError::Query)?;

    let categories: i64 = if has_categories {
        let row = client
            .query_one(
                "SELECT (SELECT count(*) FROM store_categories)::bigint AS categories",
                &[],
            )
            .map_err(DbError::Query)?;
        row.try_get("categories").map_err(DbError::Query)?
    } else {
        0
    };

    let category_codes_found: i64 = if has_categories {
        let codes: Vec<String> = CATEGORY_CODES
            .iter()
            .map(|code| (*code).to_owned())
            .collect();
        let row = client
            .query_one(
                "SELECT count(*)::bigint AS total FROM store_categories WHERE code = ANY($1)",
                &[&codes],
            )
            .map_err(DbError::Query)?;
        row.try_get("total").map_err(DbError::Query)?
    } else {
        0
    };

    let expected_columns_tables: Vec<String> = REQUIRED_COLUMNS
        .iter()
        .map(|(table, _)| (*table).to_owned())
        .collect();
    let expected_columns: Vec<String> = REQUIRED_COLUMNS
        .iter()
        .map(|(_, column)| (*column).to_owned())
        .collect();
    let columns_found: i64 = client
        .query_one(
            "SELECT count(*)::bigint AS total
             FROM information_schema.columns c
             WHERE c.table_schema = 'public'
               AND EXISTS (
                   SELECT 1
                   FROM unnest($1::text[], $2::text[]) AS req(table_name, column_name)
                   WHERE req.table_name = c.table_name AND req.column_name = c.column_name
               )",
            &[&expected_columns_tables, &expected_columns],
        )
        .map_err(DbError::Query)?
        .try_get("total")
        .map_err(DbError::Query)?;

    let migrations_applied: i64 = if has_migrations {
        let versions: Vec<String> = migrations::MIGRATIONS
            .iter()
            .map(|migration| migration.version.to_owned())
            .collect();
        let row = client
            .query_one(
                "SELECT count(*)::bigint AS total
                 FROM schema_migrations
                 WHERE version = ANY($1)",
                &[&versions],
            )
            .map_err(DbError::Query)?;
        row.try_get("total").map_err(DbError::Query)?
    } else {
        0
    };

    Ok(SchemaStatus {
        tables_found,
        tables_expected: CORE_TABLES.len() as i64,
        categories,
        category_codes_found,
        columns_found,
        columns_expected: REQUIRED_COLUMNS.len() as i64,
        migrations_applied,
        migrations_expected: migrations::MIGRATIONS.len() as i64,
    })
}
