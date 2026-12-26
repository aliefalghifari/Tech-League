//! Helper bersama integration test PostgreSQL.
//!
//! Di lokal, test database boleh dilewati bila env belum di-set. Pada CI
//! (`CI`, `GITHUB_ACTIONS`, `GITLAB_CI`) atau bila `REQUIRE_TEST_DATABASE`
//! diaktifkan, env database wajib ada dan test harus gagal bila tidak tersedia.

#![allow(dead_code)]

use std::env;

fn flag_is_enabled(name: &str) -> bool {
    let Ok(value) = env::var(name) else {
        return false;
    };
    let normalized = value.trim().to_ascii_lowercase();
    !normalized.is_empty() && !matches!(normalized.as_str(), "0" | "false" | "no" | "off")
}

pub fn database_tests_required() -> bool {
    ["CI", "GITHUB_ACTIONS", "GITLAB_CI", "REQUIRE_TEST_DATABASE"]
        .into_iter()
        .any(flag_is_enabled)
}

pub fn env_non_empty(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

pub fn optional_env_for_database_test(test_name: &str, name: &str) -> Option<String> {
    match env_non_empty(name) {
        Some(value) => Some(value),
        None if database_tests_required() => panic!(
            "{test_name}: {name} wajib di-set pada CI/wajib test database; \
             integration test PostgreSQL tidak boleh dilewati"
        ),
        None => {
            eprintln!(
                "{test_name}: dilewati karena {name} tidak di-set \
                 (lokal; set CI=true atau REQUIRE_TEST_DATABASE=1 untuk mewajibkan)"
            );
            None
        }
    }
}

pub fn optional_test_database_url(test_name: &str) -> Option<String> {
    optional_env_for_database_test(test_name, "TEST_DATABASE_URL")
}

pub fn optional_test_database_tls(test_name: &str) -> Option<(String, String)> {
    let url = optional_test_database_url(test_name)?;
    let cert = optional_env_for_database_test(test_name, "TEST_DATABASE_SSL_ROOT_CERT")?;
    Some((url, cert))
}

pub fn skip_unless_database_required(test_name: &str, reason: &str) {
    if database_tests_required() {
        panic!(
            "{test_name}: {reason}; integration test PostgreSQL wajib berjalan \
             pada CI/wajib test database"
        );
    }
    eprintln!("{test_name}: dilewati — {reason}");
}
