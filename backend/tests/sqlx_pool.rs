//! Integration test AXUM-05: pool SQLx + TLS wajib.
//!
//! Test yang membutuhkan database aktif hanya berjalan bila `TEST_DATABASE_URL`
//! dan `TEST_DATABASE_SSL_ROOT_CERT` di-set (wajib pada CI). Test error
//! konfigurasi TLS berjalan tanpa database.

mod common;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use tech_league_backend::db::sqlx_pool::{SqlxPool, SqlxPoolConfig, SqlxPoolError};

/// CA uji yang sengaja tidak dipercaya oleh server database mana pun.
const UNTRUSTED_CA_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDLzCCAhegAwIBAgIUNFg3IuQOsZ69kNeMFJVssGrM/YIwDQYJKoZIhvcNAQEL
BQAwJzElMCMGA1UEAwwcVGVjaExlYWd1ZSBUZXN0IFVudHJ1c3RlZCBDQTAeFw0y
NjEyMTkxMjM1NTFaFw0yNzAxMTgxMjM1NTFaMCcxJTAjBgNVBAMMHFRlY2hMZWFn
dWUgVGVzdCBVbnRydXN0ZWQgQ0EwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEK
AoIBAQC4hq3OcfqM56aa7+x+7L73QGeJSQ/jtcrqf2tde/qoQ8dWAGF2ykR2TbyV
Elfcp/Uul3YCbRtSM/0jUAWd+wy4yNOext3sqekR1TvHd/Hq1E/haCkUkiQKRDO8
E1XhtPu02mfBj/NdGJ9mKXB/Vy4FDYNQVf2ByV52j8zM1sgPHUM/CqWyYaYHSDXx
yhU8q8REIuENMcCgF+C3TeOvIpr1rJk3EjYaCu1Z8Zi2GyXx8igByYicLFGd1/T3
GaVD2f/mmYFmi89ogf8T78ybFtlbu0jS4kvYjJxzgCOy5QYlC9aZVeObXXWN7Yn8
WIdpGF7uzZcuNwswe4bQhBKmWgcjAgMBAAGjUzBRMB0GA1UdDgQWBBTpU6N00HrG
mR94Q4LSF6OexYJn2DAfBgNVHSMEGDAWgBTpU6N00HrGmR94Q4LSF6OexYJn2DAP
BgNVHRMBAf8EBTADAQH/MA0GCSqGSIb3DQEBCwUAA4IBAQCH27+1J1ZgC15at4I6
wCCtQGTPnOKy7xMSMbGAeB9G5u2qZx0Vf5WS2ZSZhvWS5actq84LCMTh2XgXa8Mg
t36RVbSUmCZ8cS8eUE/yT+pd95Xevhg/sHDsIYpfvfbG1YTjpAyf1zgHBbrHHnGy
KTgb3HLtP/uc8S3Ad/aiybahroda5gKYXA8wk3ScIoaBwPO1EH77MBNlDTyOcI2S
rV7xp+mQ0ykVSMM0Cq6qEPuOukAbNwyQnL+0owtOIQydwqfquZVcJx5mwidOI4qt
MmRxlre2NXgqQEJqzJ+dZp0ZMOXpjSYMfasX0UdIBvxmZdq5lJBbER1MeDLA6hSb
awgG
-----END CERTIFICATE-----
";

fn test_database() -> Option<(String, String)> {
    common::optional_test_database_tls("sqlx_pool")
}

fn url_password(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let (userinfo, _) = rest.rsplit_once('@')?;
    let (_, password) = userinfo.split_once(':')?;
    (!password.is_empty()).then(|| password.to_owned())
}

fn assert_no_credentials(message: &str, database_url: &str) {
    assert!(
        !message.contains(database_url),
        "pesan error membocorkan database_url: {message}"
    );
    if let Some(password) = url_password(database_url) {
        assert!(
            !message.contains(&password),
            "pesan error membocorkan password: {message}"
        );
    }
}

fn temp_cert_path(suffix: &str) -> PathBuf {
    let unique = format!(
        "techleague-sqlx-{}-{}-{suffix}.crt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    );
    env::temp_dir().join(unique)
}

#[tokio::test]
async fn pool_connects_and_health_check_runs_select_1() {
    let Some((database_url, cert_path)) = test_database() else {
        return;
    };
    let config = SqlxPoolConfig::new(database_url, 2, Duration::from_secs(5), cert_path);
    let pool = SqlxPool::connect(config)
        .await
        .expect("pool SQLx harus terbentuk dan koneksi awal berhasil");
    pool.health_check()
        .await
        .expect("SELECT 1 lewat pool harus berhasil");
    pool.close().await;
}

#[tokio::test]
async fn pool_reports_acquire_timeout() {
    let Some((database_url, cert_path)) = test_database() else {
        return;
    };
    // Cukup longgar untuk koneksi awal TLS ke database remote, tetapi tetap
    // diuji menunggu sampai habis saat koneksi pool penuh.
    let timeout = Duration::from_secs(3);
    let config = SqlxPoolConfig::new(database_url.clone(), 1, timeout, cert_path);
    let pool = SqlxPool::connect(config)
        .await
        .expect("pool SQLx harus terbentuk");
    let held = pool.acquire().await.expect("koneksi pertama harus didapat");
    let error = match pool.acquire().await {
        Ok(_) => panic!("acquire kedua harus timeout saat koneksi penuh"),
        Err(error) => error,
    };
    assert_eq!(error, SqlxPoolError::AcquireTimeout(timeout));
    let message = error.to_string();
    assert_no_credentials(&message, &database_url);
    drop(held);
    pool.close().await;
}

#[tokio::test]
async fn pool_rejects_untrusted_server_certificate() {
    let Some(database_url) = common::optional_test_database_url("sqlx_pool") else {
        return;
    };
    if database_url
        .to_ascii_lowercase()
        .contains("sslmode=disable")
    {
        common::skip_unless_database_required(
            "sqlx_pool::pool_rejects_untrusted_server_certificate",
            "TEST_DATABASE_URL memakai sslmode=disable (wajib TLS untuk SQLx)",
        );
        return;
    }
    let cert_path = temp_cert_path("untrusted");
    fs::write(&cert_path, UNTRUSTED_CA_PEM).expect("tulis CA uji");
    let config = SqlxPoolConfig::new(database_url.clone(), 1, Duration::from_secs(5), &cert_path);
    let result = SqlxPool::connect(config).await;
    let _ = fs::remove_file(&cert_path);
    let error = match result {
        Ok(pool) => {
            pool.close().await;
            panic!("koneksi dengan CA yang tidak dipercaya server harus gagal TLS");
        }
        Err(error) => error,
    };
    assert!(
        matches!(error, SqlxPoolError::Connect(_) | SqlxPoolError::Tls(_)),
        "error TLS tak terduga: {error}"
    );
    assert_no_credentials(&error.to_string(), &database_url);
}

#[tokio::test]
async fn invalid_tls_configuration_fails_safely() {
    let url = "postgres://toko:rahasia-sekali@127.0.0.1:1/toko";

    let missing = SqlxPoolConfig::new(
        url,
        2,
        Duration::from_secs(5),
        "cert/sertifikat-tidak-ada.crt",
    );
    let error = match SqlxPool::connect(missing).await {
        Ok(pool) => {
            pool.close().await;
            panic!("certificate path tidak tersedia harus gagal");
        }
        Err(error) => error,
    };
    assert!(matches!(
        error,
        SqlxPoolError::RootCertificateNotFound { .. }
    ));
    assert_no_credentials(&error.to_string(), url);

    let not_a_cert = SqlxPoolConfig::new(url, 2, Duration::from_secs(5), "migrations/README.md");
    let error = match SqlxPool::connect(not_a_cert).await {
        Ok(pool) => {
            pool.close().await;
            panic!("certificate tidak valid harus gagal");
        }
        Err(error) => error,
    };
    assert!(matches!(
        error,
        SqlxPoolError::InvalidRootCertificate { .. }
    ));
    assert_no_credentials(&error.to_string(), url);

    let disabled_tls = SqlxPoolConfig::new(
        "postgres://toko:rahasia-sekali@127.0.0.1:1/toko?sslmode=disable",
        2,
        Duration::from_secs(5),
        "cert/prod-ca-2021.crt",
    );
    let error = match SqlxPool::connect(disabled_tls).await {
        Ok(pool) => {
            pool.close().await;
            panic!("sslmode=disable harus ditolak");
        }
        Err(error) => error,
    };
    assert_eq!(error, SqlxPoolError::InsecureSslMode);
    assert!(!error.to_string().contains("rahasia-sekali"));
}
