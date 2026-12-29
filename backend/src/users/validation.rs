//! Validasi input domain pengguna (tanpa ketergantungan Axum).

use crate::domain::DomainError;

pub const MIN_PASSWORD_CHARS: usize = 8;
pub const MAX_PASSWORD_CHARS: usize = 128;
pub const MAX_NAME_CHARS: usize = 120;
pub const MAX_EMAIL_CHARS: usize = 254;
pub const MAX_TIMEZONE_CHARS: usize = 64;
/// Default kompatibilitas untuk akun lama/registrasi tanpa field `timezone`.
pub const DEFAULT_TIMEZONE: &str = "Asia/Jakarta";

/// Trim nama dan pastikan panjangnya wajar.
pub fn normalize_name(raw: &str) -> Result<String, DomainError> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 {
        return Err(DomainError::validation_field(
            "fullName",
            "Nama wajib diisi.",
        ));
    }
    if length > MAX_NAME_CHARS {
        return Err(DomainError::validation_field(
            "fullName",
            format!("Nama maksimal {MAX_NAME_CHARS} karakter."),
        ));
    }
    Ok(name.to_owned())
}

/// Validasi bentuk nama timezone IANA; keberadaan nama di PostgreSQL
/// diverifikasi oleh repository persisten.
pub fn normalize_timezone(raw: &str) -> Result<String, DomainError> {
    let timezone = raw.trim();
    let length = timezone.chars().count();
    let valid_shape = (1..=MAX_TIMEZONE_CHARS).contains(&length)
        && !timezone.starts_with('/')
        && !timezone.ends_with('/')
        && timezone
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '-' | '/'));
    if !valid_shape {
        return Err(DomainError::validation_field(
            "timezone",
            "Zona waktu harus berupa nama IANA yang valid, misalnya Asia/Jakarta.",
        ));
    }
    Ok(timezone.to_owned())
}

/// Validasi format email lalu normalisasi ke huruf kecil.
pub fn normalize_email(raw: &str) -> Result<String, DomainError> {
    let email = raw.trim();
    let valid = (3..=MAX_EMAIL_CHARS).contains(&email.len())
        && !email.chars().any(char::is_whitespace)
        && match email.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty()
                    && !domain.is_empty()
                    && !domain.contains('@')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
                    && domain.contains('.')
            }
            None => false,
        };
    if !valid {
        return Err(DomainError::validation_field(
            "email",
            "Format email tidak valid.",
        ));
    }
    Ok(email.to_ascii_lowercase())
}

/// Kebijakan password saat ini: 8–128 karakter (mengikuti kontrak v1).
pub fn validate_password(raw: &str) -> Result<(), DomainError> {
    let length = raw.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&length) {
        return Err(DomainError::validation_field(
            "password",
            format!("Kata sandi harus {MIN_PASSWORD_CHARS}–{MAX_PASSWORD_CHARS} karakter."),
        ));
    }
    Ok(())
}

/// Bentuk UUID kanonik 8-4-4-4-12 heksadesimal; dipakai repository SQL agar
/// ID tidak valid tidak pernah dikirim ke cast `uuid` PostgreSQL.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_name_and_email() {
        assert_eq!(normalize_name("  Alief  ").expect("nama"), "Alief");
        assert_eq!(
            normalize_email(" Alief@Example.COM ").expect("email"),
            "alief@example.com"
        );
    }

    #[test]
    fn rejects_invalid_name_and_email() {
        assert!(normalize_name("   ").is_err());
        assert!(normalize_name(&"a".repeat(MAX_NAME_CHARS + 1)).is_err());
        assert!(normalize_email("bukan-email").is_err());
        assert!(normalize_email("a@localhost").is_err());
        assert!(normalize_email("a b@example.com").is_err());
    }

    #[test]
    fn normalizes_and_validates_timezone() {
        assert_eq!(
            normalize_timezone(" Asia/Jakarta ").expect("timezone valid"),
            "Asia/Jakarta"
        );
        assert!(normalize_timezone("UTC").is_ok());
        assert!(normalize_timezone("America/Argentina/Buenos_Aires").is_ok());
        assert!(normalize_timezone("").is_err());
        assert!(normalize_timezone("Asia Jakarta").is_err());
        assert!(normalize_timezone("/Asia/Jakarta").is_err());
        assert!(normalize_timezone(&"a".repeat(MAX_TIMEZONE_CHARS + 1)).is_err());
    }

    #[test]
    fn enforces_password_length() {
        assert!(validate_password("1234567").is_err());
        assert!(validate_password("12345678").is_ok());
        assert!(validate_password(&"a".repeat(MAX_PASSWORD_CHARS)).is_ok());
        assert!(validate_password(&"a".repeat(MAX_PASSWORD_CHARS + 1)).is_err());
    }
}
