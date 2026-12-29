//! Model domain pengguna (tanpa ketergantungan HTTP/Axum).
//!
//! AXUM-03 memisahkan platform-level role dari store-level role: akun pengguna
//! hanya memiliki `platform_role` (`user`/`admin`), sedangkan peran toko
//! (`owner`/`staff`) berada di `store_members` dan belum diimplementasikan.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Role tingkat platform. Registrasi publik selalu menghasilkan [`PlatformRole::User`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlatformRole {
    #[default]
    User,
    Admin,
}

impl PlatformRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Admin => "admin",
        }
    }

    /// Hanya `user` dan `admin`; nilai store-level `owner`/`staff` ditolak.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "user" => Some(Self::User),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Alias kompatibilitas untuk tipe role platform.
pub type Role = PlatformRole;

/// Role tingkat toko (konseptual untuk `store_members`, belum dipakai AXUM-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoreRole {
    Owner,
    Staff,
}

impl StoreRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Staff => "staff",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "owner" => Some(Self::Owner),
            "staff" => Some(Self::Staff),
            _ => None,
        }
    }
}

/// Keanggotaan pengguna pada toko; disiapkan untuk skema AXUM-04 tanpa
/// persistence/endpoint pada AXUM-03.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreMembership {
    pub id: String,
    pub user_id: String,
    pub store_id: String,
    pub role: StoreRole,
    pub created_at: String,
    pub updated_at: String,
}

/// Akun pengguna lengkap, termasuk hash password yang tidak pernah diserialisasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub full_name: String,
    /// Selalu tersimpan dalam huruf kecil agar keunikan email tidak case-sensitive.
    pub email: String,
    pub password_hash: String,
    pub platform_role: PlatformRole,
    pub is_active: bool,
    /// Nama timezone IANA pengguna (mis. `Asia/Jakarta`) untuk tanggal lokal.
    pub timezone: String,
    pub created_at: String,
    pub updated_at: String,
}

impl User {
    /// Nama domain; dipertahankan sebagai accessor agar pemanggil lama mudah bermigrasi.
    pub fn name(&self) -> &str {
        &self.full_name
    }

    /// Role platform; padanan akses untuk field `platform_role`.
    pub fn platform_role(&self) -> PlatformRole {
        self.platform_role
    }
}

#[derive(Debug, Clone)]
pub struct NewUser {
    pub full_name: String,
    pub email: String,
    pub password_hash: String,
    pub platform_role: PlatformRole,
    pub timezone: String,
}

/// Perubahan parsial; `None` berarti field tidak diubah.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateUser {
    pub full_name: Option<String>,
    pub email: Option<String>,
    pub platform_role: Option<PlatformRole>,
    pub timezone: Option<String>,
}

impl UpdateUser {
    pub fn is_empty(&self) -> bool {
        self.full_name.is_none()
            && self.email.is_none()
            && self.platform_role.is_none()
            && self.timezone.is_none()
    }
}

#[derive(Debug, Clone)]
pub struct UserListQuery {
    pub page: u32,
    pub limit: u32,
    pub search: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UserPage {
    pub items: Vec<User>,
    pub total: usize,
    pub page: u32,
    pub limit: u32,
}

/// Timestamp UTC RFC3339 (`YYYY-MM-DDTHH:MM:SSZ`) untuk model in-memory.
pub fn timestamp_now() -> String {
    timestamp_from_unix(unix_now())
}

fn unix_now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(_) => 0,
    }
}

fn timestamp_from_unix(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let seconds_of_day = unix_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Konversi hari sejak 1970-01-01 ke kalender Gregorian (algoritma Howard Hinnant).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    if month <= 2 {
        year += 1;
    }
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_role_only_accepts_user_and_admin() {
        assert_eq!(PlatformRole::parse("user"), Some(PlatformRole::User));
        assert_eq!(PlatformRole::parse("admin"), Some(PlatformRole::Admin));
        assert_eq!(PlatformRole::parse("owner"), None);
        assert_eq!(PlatformRole::parse("staff"), None);
        assert_eq!(PlatformRole::parse("ADMIN"), None);
    }

    #[test]
    fn store_role_only_accepts_owner_and_staff() {
        assert_eq!(StoreRole::parse("owner"), Some(StoreRole::Owner));
        assert_eq!(StoreRole::parse("staff"), Some(StoreRole::Staff));
        assert_eq!(StoreRole::parse("admin"), None);
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(timestamp_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp_from_unix(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
