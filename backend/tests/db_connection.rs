mod common;

use tech_league_backend::db;

/// Dijalankan bila `TEST_DATABASE_URL` di-set ke database PostgreSQL yang sudah dimigrasi.
#[test]
fn connects_and_verifies_schema() {
    let Some(database_url) = common::optional_test_database_url("db_connection") else {
        return;
    };

    let mut client = db::connect(&database_url).expect("koneksi ke PostgreSQL test harus berhasil");
    let status = db::verify_schema(&mut client).expect("verifikasi skema harus berhasil");

    assert_eq!(
        status.tables_found, status.tables_expected,
        "semua tabel inti harus ada; terapkan backend/migrations/ lebih dulu"
    );
    assert!(
        status.categories >= db::MIN_CATEGORIES,
        "seed kategori belum lengkap: {}",
        status.categories
    );
    assert!(status.is_ready());
}
