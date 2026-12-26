//! Verifikasi katalog skema AXUM-04 pada database yang sudah dimigrasi.
//! Dilewati di lokal bila `TEST_DATABASE_URL` tidak di-set; pada CI/wajib test
//! database env tersebut wajib tersedia.

mod common;

use postgres::Client;
use tech_league_backend::db;

fn connect() -> Option<Client> {
    let database_url = common::optional_test_database_url("migration_axum04")?;
    Some(db::connect(&database_url).expect("koneksi ke PostgreSQL test harus berhasil"))
}

fn constraint_defs(client: &mut Client, table: &str) -> Vec<(String, String)> {
    client
        .query(
            "SELECT conname, pg_get_constraintdef(oid)
             FROM pg_constraint
             WHERE connamespace = 'public'::regnamespace AND conrelid = ($1::text)::regclass",
            &[&table],
        )
        .expect("query constraint harus berhasil")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

fn column(client: &mut Client, table: &str, name: &str) -> (String, String, Option<String>) {
    let row = client
        .query_one(
            "SELECT udt_name, is_nullable, column_default
             FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2",
            &[&table, &name],
        )
        .expect("kolom wajib AXUM-04 harus ada");
    (row.get(0), row.get(1), row.get(2))
}

#[test]
fn users_has_platform_role_and_account_columns() {
    let Some(mut client) = connect() else {
        return;
    };

    assert_eq!(column(&mut client, "users", "id").0, "uuid");
    assert_eq!(column(&mut client, "users", "full_name").1, "NO");
    assert_eq!(
        column(&mut client, "users", "store_id").1,
        "YES",
        "store_id legacy harus nullable"
    );

    let (platform_type, platform_nullable, platform_default) =
        column(&mut client, "users", "platform_role");
    assert_eq!(platform_type, "text");
    assert_eq!(platform_nullable, "NO");
    assert!(
        platform_default
            .as_deref()
            .is_some_and(|value| value.contains("'user'")),
        "default platform_role harus 'user': {platform_default:?}"
    );

    let (active_type, active_nullable, active_default) = column(&mut client, "users", "is_active");
    assert_eq!(active_type, "bool");
    assert_eq!(active_nullable, "NO");
    assert!(
        active_default
            .as_deref()
            .is_some_and(|value| value == "true"),
        "default is_active harus true: {active_default:?}"
    );

    let constraints = constraint_defs(&mut client, "users");
    let platform_check = constraints
        .iter()
        .find(|(name, _)| name == "users_platform_role_check")
        .map(|(_, def)| def)
        .expect("CHECK platform_role harus ada");
    assert!(platform_check.contains("'user'") && platform_check.contains("'admin'"));
    assert!(!platform_check.contains("'owner'") && !platform_check.contains("'staff'"));
}

#[test]
fn store_members_has_fk_unique_and_role_check() {
    let Some(mut client) = connect() else {
        return;
    };

    for name in [
        "id",
        "user_id",
        "store_id",
        "role",
        "created_at",
        "updated_at",
    ] {
        let (_, nullable, _) = column(&mut client, "store_members", name);
        assert_eq!(nullable, "NO", "{name} harus NOT NULL");
    }
    assert_eq!(column(&mut client, "store_members", "id").0, "uuid");

    let constraints = constraint_defs(&mut client, "store_members");
    let find = |name: &str| {
        constraints
            .iter()
            .find(|(constraint, _)| constraint == name)
            .map(|(_, def)| def.as_str())
            .unwrap_or_else(|| panic!("constraint {name} harus ada"))
    };
    assert!(find("store_members_user_id_fkey").contains("REFERENCES users(id)"));
    assert!(find("store_members_user_id_fkey").contains("ON DELETE CASCADE"));
    assert!(find("store_members_store_id_fkey").contains("REFERENCES stores(id)"));
    assert_eq!(
        find("store_members_user_store_key"),
        "UNIQUE (user_id, store_id)"
    );

    let role_check = find("store_members_role_check");
    assert!(role_check.contains("'owner'") && role_check.contains("'staff'"));
    assert!(!role_check.contains("'admin'") && !role_check.contains("'user'"));
}

#[test]
fn migrations_ledger_and_refresh_sessions_fk_are_aligned() {
    let Some(mut client) = connect() else {
        return;
    };

    let versions: Vec<String> = db::migrations::MIGRATIONS
        .iter()
        .map(|migration| migration.version.to_owned())
        .collect();
    let applied: Vec<String> = client
        .query(
            "SELECT version FROM schema_migrations WHERE version = ANY($1)",
            &[&versions],
        )
        .expect("query ledger harus berhasil")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        applied.len(),
        versions.len(),
        "semua migrasi harus tercatat"
    );

    let has_refresh = client
        .query_one(
            "SELECT to_regclass('public.refresh_sessions') IS NOT NULL AS present",
            &[],
        )
        .expect("cek refresh_sessions harus berhasil")
        .get::<_, bool>("present");
    if has_refresh {
        let constraints = constraint_defs(&mut client, "refresh_sessions");
        let fks: Vec<&str> = constraints
            .iter()
            .filter(|(_, def)| def.starts_with("FOREIGN KEY"))
            .map(|(_, def)| def.as_str())
            .collect();
        assert!(
            fks.iter().any(|def| def.contains("REFERENCES users(id)")),
            "FK refresh_sessions harus ke users baru: {fks:?}"
        );
        assert!(
            fks.iter().all(|def| !def.contains("users_supabase_legacy")),
            "FK refresh_sessions tidak boleh ke tabel legacy: {fks:?}"
        );
    }
}
