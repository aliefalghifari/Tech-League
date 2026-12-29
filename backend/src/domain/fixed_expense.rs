//! Recurrence fixed expense berbasis tanggal kalender (`DATE`).
//!
//! Perhitungan tidak memakai timestamp atau durasi tetap. Anchor asli
//! (`cycle_start_date`) selalu dipertahankan agar clamping bulanan/tahunan
//! tidak menghasilkan drift.

use std::fmt;

/// Tanggal kalender Gregorian murni tanpa komponen waktu/zona.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

/// Frekuensi recurrence MVP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Frequency {
    Weekly,
    Monthly,
    Yearly,
}

impl Frequency {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            "yearly" => Some(Self::Yearly),
            _ => None,
        }
    }
}

impl CivilDate {
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        if day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Parse ketat `YYYY-MM-DD` dan validasi tanggal kalender Gregorian.
    pub fn parse(raw: &str) -> Option<Self> {
        let bytes = raw.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let digits = |range: std::ops::Range<usize>| -> Option<i32> {
            let mut value = 0_i32;
            for &byte in &bytes[range] {
                if !byte.is_ascii_digit() {
                    return None;
                }
                value = value * 10 + i32::from(byte - b'0');
            }
            Some(value)
        };
        let year = digits(0..4)?;
        let month = digits(5..7)?;
        let day = digits(8..10)?;
        let month = u32::try_from(month).ok()?;
        let day = u32::try_from(day).ok()?;
        Self::new(year, month, day)
    }

    /// Tambah sejumlah hari kalender; `None` bila melampaui tahun 9999.
    pub fn add_days(self, days: u32) -> Option<Self> {
        let mut date = self;
        for _ in 0..days {
            let limit = days_in_month(date.year, date.month);
            if date.day < limit {
                date.day += 1;
                continue;
            }
            if date.month < 12 {
                date.month += 1;
                date.day = 1;
                continue;
            }
            if date.year >= 9999 {
                return None;
            }
            date.year += 1;
            date.month = 1;
            date.day = 1;
        }
        Some(date)
    }
}

impl fmt::Display for CivilDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Occurrence berikutnya setelah `current` berdasarkan anchor `anchor`.
///
/// Weekly: +7 hari kalender. Monthly: bulan kalender berikutnya dengan hari
/// anchor di-clamp ke akhir bulan. Yearly: tahun berikutnya dengan bulan/hari
/// anchor di-clamp ke akhir bulan (mis. 29 Februari).
pub fn next_occurrence(
    anchor: CivilDate,
    current: CivilDate,
    frequency: Frequency,
) -> Option<CivilDate> {
    if current < anchor {
        return None;
    }
    match frequency {
        Frequency::Weekly => current.add_days(7),
        Frequency::Monthly => {
            let (year, month) = if current.month == 12 {
                if current.year >= 9999 {
                    return None;
                }
                (current.year + 1, 1)
            } else {
                (current.year, current.month + 1)
            };
            let day = anchor.day.min(days_in_month(year, month));
            CivilDate::new(year, month, day)
        }
        Frequency::Yearly => {
            if current.year >= 9999 {
                return None;
            }
            let year = current.year + 1;
            let month = anchor.month;
            let day = anchor.day.min(days_in_month(year, month));
            CivilDate::new(year, month, day)
        }
    }
}

/// Apakah occurrence sudah eligible dibuatkan reminder pada tanggal lokal
/// `today` (H-7 inklusif, termasuk yang sudah lewat jatuh tempo).
pub fn is_reminder_eligible(today: CivilDate, due_date: CivilDate) -> bool {
    today
        .add_days(7)
        .map(|cutoff| due_date <= cutoff)
        .unwrap_or(true)
}

/// Overdue hanya ketika tanggal lokal pengguna lebih besar dari due date.
pub fn is_overdue(today: CivilDate, due_date: CivilDate) -> bool {
    today > due_date
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(raw: &str) -> CivilDate {
        CivilDate::parse(raw).expect("tanggal valid")
    }

    #[test]
    fn parses_and_validates_calendar_dates() {
        assert_eq!(date("2028-02-29").to_string(), "2028-02-29");
        assert!(CivilDate::parse("2027-02-29").is_none());
        assert!(CivilDate::parse("2026-13-01").is_none());
        assert!(CivilDate::parse("2026-04-31").is_none());
        assert!(CivilDate::parse("2026-1-01").is_none());
        assert!(CivilDate::parse("abcd-01-01").is_none());
    }

    #[test]
    fn weekly_adds_seven_calendar_days() {
        let anchor = date("2026-01-28");
        let next = next_occurrence(anchor, anchor, Frequency::Weekly).expect("minggu berikutnya");
        assert_eq!(next, date("2026-02-04"));
        let next = next_occurrence(anchor, next, Frequency::Weekly).expect("minggu berikutnya");
        assert_eq!(next, date("2026-02-11"));
    }

    #[test]
    fn monthly_31_clamps_then_returns_to_anchor_day() {
        let anchor = date("2026-01-31");
        let mut current = anchor;
        let expected = [
            "2026-01-31",
            "2026-02-28",
            "2026-03-31",
            "2026-04-30",
            "2026-05-31",
        ];
        for raw in expected {
            assert_eq!(current, date(raw));
            if let Some(next) = next_occurrence(anchor, current, Frequency::Monthly) {
                current = next;
            }
        }
    }

    #[test]
    fn monthly_february_handles_leap_and_non_leap_years() {
        let anchor_leap = date("2024-01-31");
        let feb_leap = next_occurrence(anchor_leap, anchor_leap, Frequency::Monthly)
            .expect("Februari kabisat");
        assert_eq!(feb_leap, date("2024-02-29"));
        assert_eq!(
            next_occurrence(anchor_leap, feb_leap, Frequency::Monthly).expect("Maret"),
            date("2024-03-31")
        );

        let anchor_non_leap = date("2025-01-31");
        let feb = next_occurrence(anchor_non_leap, anchor_non_leap, Frequency::Monthly)
            .expect("Februari non-kabisat");
        assert_eq!(feb, date("2025-02-28"));
        assert_eq!(
            next_occurrence(anchor_non_leap, feb, Frequency::Monthly).expect("Maret"),
            date("2025-03-31")
        );
    }

    #[test]
    fn monthly_after_short_month_does_not_drift() {
        let anchor = date("2026-01-30");
        let feb = next_occurrence(anchor, anchor, Frequency::Monthly).expect("Februari");
        assert_eq!(feb, date("2026-02-28"));
        let mar = next_occurrence(anchor, feb, Frequency::Monthly).expect("Maret");
        assert_eq!(mar, date("2026-03-30"));
        let apr = next_occurrence(anchor, mar, Frequency::Monthly).expect("April");
        assert_eq!(apr, date("2026-04-30"));
        let may = next_occurrence(anchor, apr, Frequency::Monthly).expect("Mei");
        assert_eq!(may, date("2026-05-30"));
    }

    #[test]
    fn yearly_leap_day_returns_to_anchor_on_next_leap_year() {
        let anchor = date("2028-02-29");
        let mut current = anchor;
        let expected = [
            "2028-02-29",
            "2029-02-28",
            "2030-02-28",
            "2031-02-28",
            "2032-02-29",
        ];
        for raw in expected {
            assert_eq!(current, date(raw));
            if let Some(next) = next_occurrence(anchor, current, Frequency::Yearly) {
                current = next;
            }
        }
    }

    #[test]
    fn occurrence_and_boundary_helpers_use_calendar_days() {
        let today = date("2026-01-25");
        assert!(!is_reminder_eligible(today, date("2026-02-02")));
        assert!(is_reminder_eligible(today, date("2026-02-01")));
        assert!(is_reminder_eligible(today, date("2026-01-25")));
        assert!(is_overdue(date("2026-01-26"), date("2026-01-25")));
        assert!(!is_overdue(date("2026-01-25"), date("2026-01-25")));
        assert!(
            next_occurrence(date("2026-01-31"), date("2026-01-30"), Frequency::Weekly).is_none()
        );
    }
}
