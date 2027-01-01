//! Migration ledger dan runner sederhana untuk migrasi SQL bernomor.

use postgres::Client;
use sha2::{Digest, Sha256};

use crate::db::{CORE_TABLES, DbError, MIN_CATEGORIES};

pub struct Migration {
    pub version: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: [Migration; 14] = [
    Migration {
        version: "0001_init_schema.sql",
        sql: include_str!("../../migrations/0001_init_schema.sql"),
    },
    Migration {
        version: "0002_seed_store_categories.sql",
        sql: include_str!("../../migrations/0002_seed_store_categories.sql"),
    },
    Migration {
        version: "0003_integrity_constraints.sql",
        sql: include_str!("../../migrations/0003_integrity_constraints.sql"),
    },
    Migration {
        version: "0004_users_auth_and_store_members.sql",
        sql: include_str!("../../migrations/0004_users_auth_and_store_members.sql"),
    },
    Migration {
        version: "0005_refresh_sessions.sql",
        sql: include_str!("../../migrations/0005_refresh_sessions.sql"),
    },
    Migration {
        version: "0006_financial_schema_foundation.sql",
        sql: include_str!("../../migrations/0006_financial_schema_foundation.sql"),
    },
    Migration {
        version: "0007_financial_void_cash_movement_guard.sql",
        sql: include_str!("../../migrations/0007_financial_void_cash_movement_guard.sql"),
    },
    Migration {
        version: "0008_financial_void_reversal_guard.sql",
        sql: include_str!("../../migrations/0008_financial_void_reversal_guard.sql"),
    },
    Migration {
        version: "0009_financial_order_income_defaults.sql",
        sql: include_str!("../../migrations/0009_financial_order_income_defaults.sql"),
    },
    Migration {
        version: "0010_stock_movement_actor_store_members.sql",
        sql: include_str!("../../migrations/0010_stock_movement_actor_store_members.sql"),
    },
    Migration {
        version: "0011_fixed_expense_templates_reminders.sql",
        sql: include_str!("../../migrations/0011_fixed_expense_templates_reminders.sql"),
    },
    Migration {
        version: "0012_financial_transaction_corrections.sql",
        sql: include_str!("../../migrations/0012_financial_transaction_corrections.sql"),
    },
    Migration {
        version: "0013_order_payment_account_selection.sql",
        sql: include_str!("../../migrations/0013_order_payment_account_selection.sql"),
    },
    Migration {
        version: "0014_default_fixed_expense_category_other.sql",
        sql: include_str!("../../migrations/0014_default_fixed_expense_category_other.sql"),
    },
];

pub fn latest_version() -> &'static str {
    MIGRATIONS
        .last()
        .map(|migration| migration.version)
        .unwrap_or("")
}

fn checksum(sql: &str) -> String {
    let digest = Sha256::digest(sql.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn ensure_ledger(client: &mut Client) -> Result<(), DbError> {
    client
        .batch_execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version     text PRIMARY KEY,
                checksum    text NOT NULL,
                applied_at  timestamptz NOT NULL DEFAULT now()
            )",
        )
        .map_err(DbError::Query)
}

fn ledger_count(client: &mut Client) -> Result<i64, DbError> {
    client
        .query_one(
            "SELECT count(*)::bigint AS total FROM schema_migrations",
            &[],
        )
        .map_err(DbError::Query)?
        .try_get("total")
        .map_err(DbError::Query)
}

fn legacy_schema_state(client: &mut Client) -> Result<(bool, bool), DbError> {
    let expected: Vec<String> = CORE_TABLES.iter().map(|name| (*name).to_owned()).collect();
    let row = client
        .query_one(
            "SELECT
                EXISTS (SELECT 1 FROM pg_tables WHERE schemaname = 'public' AND tablename = 'stores') AS has_stores,
                (SELECT count(*)::bigint FROM pg_tables WHERE schemaname = 'public' AND tablename = ANY($1)) AS core_tables,
                EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'order_items_store_integrity') AS has_integrity_migration",
            &[&expected],
        )
        .map_err(DbError::Query)?;
    let has_stores: bool = row.try_get("has_stores").map_err(DbError::Query)?;
    let has_integrity: bool = row
        .try_get("has_integrity_migration")
        .map_err(DbError::Query)?;
    let core_tables: i64 = row.try_get("core_tables").map_err(DbError::Query)?;
    if core_tables != CORE_TABLES.len() as i64 {
        return Err(DbError::Migration(format!(
            "skema lama tidak lengkap: hanya {core_tables}/{} tabel inti ditemukan",
            CORE_TABLES.len()
        )));
    }
    Ok((has_stores, has_integrity))
}

fn legacy_categories_ready(client: &mut Client) -> Result<bool, DbError> {
    let total: i64 = client
        .query_one(
            "SELECT count(*)::bigint AS total FROM store_categories",
            &[],
        )
        .map_err(DbError::Query)?
        .try_get("total")
        .map_err(DbError::Query)?;
    Ok(total >= MIN_CATEGORIES)
}

/// Terapkan migrasi yang belum tercatat. Database kosong menjalankan semua migrasi;
/// database lama tanpa ledger dibaseline setelah invariant dasar diverifikasi.
///
/// Setiap migrasi dijalankan dalam satu transaksi bersama pencatatan ledger-nya,
/// sehingga DDL tidak pernah ter-commit tanpa catatan versi (dan sebaliknya).
pub fn run_migrations(client: &mut Client) -> Result<Vec<String>, DbError> {
    ensure_ledger(client)?;

    if ledger_count(client)? == 0 {
        let row = client
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM pg_tables WHERE schemaname = 'public' AND tablename = 'stores') AS has_stores",
                &[],
            )
            .map_err(DbError::Query)?;
        let has_stores: bool = row.try_get("has_stores").map_err(DbError::Query)?;
        if has_stores {
            let (_has_stores, has_integrity) = legacy_schema_state(client)?;
            let mut baseline = vec![MIGRATIONS[0].version, MIGRATIONS[1].version];
            if has_integrity {
                baseline.push(MIGRATIONS[2].version);
            } else if !legacy_categories_ready(client)? {
                return Err(DbError::Migration(
                    "skema lama belum memiliki seed kategori lengkap".to_owned(),
                ));
            }
            let mut tx = client.transaction().map_err(DbError::Query)?;
            for version in baseline {
                if let Some(migration) = MIGRATIONS.iter().find(|m| m.version == version) {
                    record_migration(&mut tx, migration)?;
                }
            }
            tx.commit().map_err(DbError::Query)?;
        }
    }

    let existing: Vec<(String, String)> = client
        .query("SELECT version, checksum FROM schema_migrations", &[])
        .map_err(DbError::Query)?
        .into_iter()
        .map(|row| {
            Ok((
                row.try_get("version").map_err(DbError::Query)?,
                row.try_get("checksum").map_err(DbError::Query)?,
            ))
        })
        .collect::<Result<Vec<_>, DbError>>()?;

    for migration in &MIGRATIONS {
        let expected_checksum = checksum(migration.sql);
        if let Some((_, stored)) = existing
            .iter()
            .find(|(version, _)| version == migration.version)
            && stored != &expected_checksum
        {
            return Err(DbError::Migration(format!(
                "checksum {} tidak cocok dengan ledger (file migrasi lama diubah?)",
                migration.version
            )));
        }
    }

    let mut applied_now = Vec::new();
    for migration in &MIGRATIONS {
        if existing
            .iter()
            .any(|(version, _)| version == migration.version)
        {
            continue;
        }
        apply_migration(client, migration)?;
        applied_now.push(migration.version.to_owned());
    }
    Ok(applied_now)
}

/// Jalankan satu migrasi dan catat ledger-nya dalam transaksi yang sama.
///
/// Skrip migrasi ditulis dengan `BEGIN`/`COMMIT` sendiri agar bisa dipakai lewat
/// `psql`; statement kontrol transaksi itu dibuang supaya runner memegang satu
/// transaksi untuk DDL + ledger.
fn apply_migration(client: &mut Client, migration: &Migration) -> Result<(), DbError> {
    let mut tx = client.transaction().map_err(DbError::Query)?;
    tx.batch_execute(&script_without_transaction_control(migration.sql))
        .map_err(|err| DbError::Migration(format!("{} gagal: {err}", migration.version)))?;
    record_migration(&mut tx, migration)?;
    tx.commit()
        .map_err(|err| DbError::Migration(format!("{} gagal commit: {err}", migration.version)))?;
    Ok(())
}

fn record_migration<C: postgres::GenericClient>(
    client: &mut C,
    migration: &Migration,
) -> Result<(), DbError> {
    client
        .execute(
            "INSERT INTO schema_migrations (version, checksum) VALUES ($1, $2)
             ON CONFLICT (version) DO NOTHING",
            &[&migration.version, &checksum(migration.sql)],
        )
        .map_err(DbError::Query)?;
    Ok(())
}

/// Buang statement kontrol transaksi tingkat atas (`BEGIN`, `COMMIT`, `ROLLBACK`, ...)
/// tanpa menyentuh isi string, komentar, atau body dollar-quoted (mis. fungsi PL/pgSQL).
fn script_without_transaction_control(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut statement = String::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                let end = skip_single_quote(bytes, i);
                statement.push_str(&sql[i..end]);
                i = end;
            }
            b'"' => {
                let end = skip_double_quote(bytes, i);
                statement.push_str(&sql[i..end]);
                i = end;
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i = skip_line_comment(bytes, i);
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = skip_block_comment(bytes, i);
            }
            b'$' => {
                if let Some(end) = skip_dollar_quoted(bytes, i) {
                    statement.push_str(&sql[i..end]);
                    i = end;
                } else {
                    statement.push('$');
                    i += 1;
                }
            }
            b';' => {
                statement.push(';');
                if !is_transaction_control(&statement) {
                    out.push_str(&statement);
                }
                statement.clear();
                i += 1;
            }
            _ => {
                let ch = sql[i..].chars().next().expect("batas UTF-8 valid");
                statement.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    if !is_transaction_control(&statement) {
        out.push_str(&statement);
    }
    out
}

/// Cocokkan statement dengan bentuk kontrol transaksi yang aman dibuang.
fn is_transaction_control(statement: &str) -> bool {
    let bytes = statement.as_bytes();
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b if b.is_ascii_whitespace() => i += 1,
            b';' => i += 1,
            b'-' if bytes.get(i + 1) == Some(&b'-') => i = skip_line_comment(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_block_comment(bytes, i),
            b if b.is_ascii_alphabetic() => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                words.push(statement[start..i].to_ascii_uppercase());
            }
            _ => return false,
        }
    }
    matches!(
        words.join(" ").as_str(),
        "BEGIN"
            | "BEGIN WORK"
            | "BEGIN TRANSACTION"
            | "START TRANSACTION"
            | "COMMIT"
            | "COMMIT WORK"
            | "COMMIT TRANSACTION"
            | "END"
            | "END WORK"
            | "END TRANSACTION"
            | "ROLLBACK"
            | "ROLLBACK WORK"
            | "ROLLBACK TRANSACTION"
            | "ABORT"
            | "ABORT WORK"
    )
}

fn skip_single_quote(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_double_quote(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if bytes.get(i + 1) == Some(&b'"') {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_line_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn skip_block_comment(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            depth += 1;
            i += 2;
        } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
            depth = depth.saturating_sub(1);
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    bytes.len()
}

/// Kembalikan indeks setelah penutup dollar-quoted string, atau `None` bila
/// `$` bukan pembuka tag (mis. placeholder `$1`).
fn skip_dollar_quoted(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    if bytes.get(i) != Some(&b'$') {
        let first = *bytes.get(i)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        if bytes.get(i) != Some(&b'$') {
            return None;
        }
    }
    let delimiter_end = i + 1;
    let delimiter = &bytes[start..delimiter_end];
    let mut j = delimiter_end;
    while j + delimiter.len() <= bytes.len() {
        if &bytes[j..j + delimiter.len()] == delimiter {
            return Some(j + delimiter.len());
        }
        j += 1;
    }
    Some(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database_tests_required() -> bool {
        ["CI", "GITHUB_ACTIONS", "GITLAB_CI", "REQUIRE_TEST_DATABASE"]
            .into_iter()
            .any(|name| {
                std::env::var(name).ok().is_some_and(|value| {
                    let normalized = value.trim().to_ascii_lowercase();
                    !normalized.is_empty()
                        && !matches!(normalized.as_str(), "0" | "false" | "no" | "off")
                })
            })
    }

    fn optional_test_database_url() -> Option<String> {
        let value = std::env::var("TEST_DATABASE_URL")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        match value {
            Some(url) => Some(url),
            None if database_tests_required() => panic!(
                "migrations::tests: TEST_DATABASE_URL wajib di-set pada CI/wajib test database; \
                 integration test PostgreSQL tidak boleh dilewati"
            ),
            None => {
                eprintln!(
                    "migrations::tests: dilewati karena TEST_DATABASE_URL tidak di-set \
                     (lokal; set CI=true atau REQUIRE_TEST_DATABASE=1 untuk mewajibkan)"
                );
                None
            }
        }
    }

    #[test]
    fn strips_top_level_transaction_control() {
        let sql = "-- catatan\nBEGIN;\nCREATE TABLE t (id int);\nCOMMIT;\n";
        let script = script_without_transaction_control(sql);

        assert!(!script.to_uppercase().contains("BEGIN"));
        assert!(!script.to_uppercase().contains("COMMIT"));
        assert!(script.contains("CREATE TABLE t"));
    }

    #[test]
    fn keeps_function_body_blocks() {
        let sql = "BEGIN;\nCREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS $$\n\
                   BEGIN\n  RETURN NEW;\nEND;\n$$;\nCOMMIT;\n";
        let script = script_without_transaction_control(sql);

        assert!(script.contains("BEGIN\n  RETURN NEW;\nEND;"));
        assert!(script.trim_start().starts_with("CREATE FUNCTION"));
    }

    #[test]
    fn keeps_semicolons_inside_strings_and_comments() {
        let sql = "BEGIN;\nINSERT INTO t VALUES ('a;b', $tag$ ; COMMIT; $tag$); -- ;\n\
                   /* ; COMMIT; */\nCOMMIT;\n";
        let script = script_without_transaction_control(sql);

        assert!(script.contains("'a;b'"));
        assert_eq!(script.matches("COMMIT").count(), 1);
    }

    #[test]
    fn keeps_rollback_to_savepoint() {
        let sql = "ROLLBACK TO SAVEPOINT sp;\n";
        let script = script_without_transaction_control(sql);

        assert!(script.contains("ROLLBACK TO SAVEPOINT sp;"));
    }

    #[test]
    fn strips_mixed_case_transaction_control() {
        let script = script_without_transaction_control("start transaction;\nCommit work;\n");

        assert!(script.trim().is_empty());
    }

    #[test]
    fn failed_migration_rolls_back_schema_and_ledger() {
        let Some(database_url) = optional_test_database_url() else {
            return;
        };

        let mut client = crate::db::connect(&database_url).expect("koneksi PostgreSQL test");
        ensure_ledger(&mut client).expect("ledger migrasi siap");
        let version = "0000_atomicity_probe.sql";
        let migration = Migration {
            version,
            sql: "BEGIN;\nCREATE TABLE atomicity_probe (id integer);\nSELECT 1 / 0;\nCOMMIT;\n",
        };

        let result = apply_migration(&mut client, &migration);
        let table_exists: bool = client
            .query_one(
                "SELECT to_regclass('atomicity_probe') IS NOT NULL AS present",
                &[],
            )
            .expect("cek tabel probe")
            .get("present");
        let ledger_rows: i64 = client
            .query_one(
                "SELECT count(*)::bigint AS total FROM schema_migrations WHERE version = $1",
                &[&version],
            )
            .expect("cek ledger")
            .get("total");
        client
            .batch_execute("DROP TABLE IF EXISTS atomicity_probe")
            .expect("bersihkan tabel probe");
        client
            .execute(
                "DELETE FROM schema_migrations WHERE version = $1",
                &[&version],
            )
            .expect("bersihkan ledger probe");

        assert!(
            result.is_err(),
            "migrasi yang gagal harus mengembalikan error"
        );
        assert!(!table_exists, "DDL migrasi yang gagal harus di-rollback");
        assert_eq!(ledger_rows, 0, "ledger tidak boleh mencatat migrasi gagal");
    }
}
