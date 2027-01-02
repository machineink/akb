// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
//! RFC 3339 timestamps as OKF v0.3 §5 defines them.
//!
//! Two forms are valid: a `date-time` with an explicit offset
//! (`2026-06-30T14:00:00Z`) and a `full-date` (`2026-06-30`, meaning the
//! start of that day in UTC). A date-time *without* an offset is invalid
//! (OKF §13.2). Everything is plain integer arithmetic so it runs on
//! `wasm32-unknown-unknown`; the current time is always passed in.

use std::cmp::Ordering;
use std::fmt;

/// An absolute instant: seconds and nanoseconds since the Unix epoch (UTC).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Instant {
    /// Seconds since 1970-01-01T00:00:00Z.
    pub secs: i64,
    /// Sub-second nanoseconds (0..1e9).
    pub nanos: u32,
}

/// Which RFC 3339 form a timestamp used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimestampForm {
    /// `date-time` with an offset.
    DateTime,
    /// `full-date`: start of the day in UTC.
    DateOnly,
}

/// Why a timestamp did not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimestampError {
    /// Empty value.
    #[error("empty timestamp")]
    Empty,
    /// A date-time without `Z` or `±HH:MM` (OKF v0.3 §5: not valid).
    #[error("date-time has no UTC offset")]
    NoOffset,
    /// Anything else.
    #[error("not an RFC 3339 date-time or full-date")]
    Malformed,
}

impl Instant {
    /// Construct from seconds since the epoch.
    pub const fn from_secs(secs: i64) -> Self {
        Self { secs, nanos: 0 }
    }

    /// Construct from milliseconds since the epoch (e.g. JavaScript `Date.now()`).
    pub fn from_millis(ms: i64) -> Self {
        Self {
            secs: ms.div_euclid(1000),
            nanos: (ms.rem_euclid(1000) as u32) * 1_000_000,
        }
    }

    /// The current time from the system clock. Not available on `wasm32-unknown-unknown`,
    /// where callers pass `Date.now()` via [`Instant::from_millis`].
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn now() -> Self {
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            secs: d.as_secs() as i64,
            nanos: d.subsec_nanos(),
        }
    }

    /// Parse an OKF timestamp, returning the instant and the form used.
    pub fn parse_okf(s: &str) -> Result<(Self, TimestampForm), TimestampError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(TimestampError::Empty);
        }
        let b = s.as_bytes();
        let (y, m, d) = parse_date(b).ok_or(TimestampError::Malformed)?;
        if b.len() == 10 {
            return Ok((
                Self::from_secs(days_from_civil(y, m, d) * 86_400),
                TimestampForm::DateOnly,
            ));
        }
        if !matches!(b[10], b'T' | b't' | b' ') || b.len() < 19 {
            return Err(TimestampError::Malformed);
        }
        let hh = two(b, 11).ok_or(TimestampError::Malformed)?;
        let mm = two(b, 14).ok_or(TimestampError::Malformed)?;
        let ss = two(b, 17).ok_or(TimestampError::Malformed)?;
        if b[13] != b':' || b[16] != b':' || hh > 23 || mm > 59 || ss > 60 {
            return Err(TimestampError::Malformed);
        }
        let mut i = 19;
        let mut nanos: u32 = 0;
        if i < b.len() && b[i] == b'.' {
            i += 1;
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i == start {
                return Err(TimestampError::Malformed);
            }
            let frac = &s[start..i.min(start + 9)];
            let mut n: u32 = frac.parse().map_err(|_| TimestampError::Malformed)?;
            for _ in frac.len()..9 {
                n *= 10;
            }
            nanos = n;
        }
        let offset_secs: i64 = match b.get(i) {
            None => return Err(TimestampError::NoOffset),
            Some(b'Z' | b'z') if i + 1 == b.len() => 0,
            Some(&sign @ (b'+' | b'-')) if i + 6 == b.len() && b[i + 3] == b':' => {
                let oh = two(b, i + 1).ok_or(TimestampError::Malformed)?;
                let om = two(b, i + 4).ok_or(TimestampError::Malformed)?;
                if oh > 23 || om > 59 {
                    return Err(TimestampError::Malformed);
                }
                let v = (oh * 3600 + om * 60) as i64;
                if sign == b'+' { v } else { -v }
            }
            _ => return Err(TimestampError::Malformed),
        };
        let secs = days_from_civil(y, m, d) * 86_400 + (hh * 3600 + mm * 60 + ss.min(59)) as i64
            - offset_secs;
        Ok((Self { secs, nanos }, TimestampForm::DateTime))
    }

    /// Parse leniently: like [`parse_okf`](Self::parse_okf) but a date-time without an offset
    /// is read as UTC (AI-XF §5.6 allows this for non-compared keys, with a warning).
    pub fn parse_lenient(s: &str) -> Option<Self> {
        match Self::parse_okf(s) {
            Ok((t, _)) => Some(t),
            Err(TimestampError::NoOffset) => Self::parse_okf(&format!("{}Z", s.trim()))
                .ok()
                .map(|(t, _)| t),
            Err(_) => None,
        }
    }

    /// Civil UTC date `(year, month, day)` of this instant.
    pub fn date(&self) -> (i64, u32, u32) {
        civil_from_days(self.secs.div_euclid(86_400))
    }

    /// Format as `YYYY-MM-DD`.
    pub fn to_date_string(&self) -> String {
        let (y, m, d) = self.date();
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// Format as RFC 3339 UTC with second precision (`YYYY-MM-DDTHH:MM:SSZ`).
    pub fn to_rfc3339(&self) -> String {
        let day_secs = self.secs.rem_euclid(86_400);
        format!(
            "{}T{:02}:{:02}:{:02}Z",
            self.to_date_string(),
            day_secs / 3600,
            (day_secs % 3600) / 60,
            day_secs % 60
        )
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

/// Compare two OKF timestamp strings; `None` when either does not parse.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a, _) = Instant::parse_okf(a).ok()?;
    let (b, _) = Instant::parse_okf(b).ok()?;
    Some(a.cmp(&b))
}

/// `true` for `YYYY-MM-DD` exactly (log.md headings, OKF §9).
pub fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && parse_date(b).is_some()
}

fn two(b: &[u8], i: usize) -> Option<u32> {
    let (x, y) = (*b.get(i)?, *b.get(i + 1)?);
    if x.is_ascii_digit() && y.is_ascii_digit() {
        Some(((x - b'0') * 10 + (y - b'0')) as u32)
    } else {
        None
    }
}

fn parse_date(b: &[u8]) -> Option<(i64, u32, u32)> {
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' || !b[..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let y = std::str::from_utf8(&b[..4]).ok()?.parse::<i64>().ok()?;
    let m = two(b, 5)?;
    let d = two(b, 8)?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    Some((y, m, d))
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

// Howard Hinnant's civil-from-days algorithms.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let (t, f) = Instant::parse_okf("2026-06-30T14:00:00Z").unwrap();
        assert_eq!(f, TimestampForm::DateTime);
        assert_eq!(t.to_rfc3339(), "2026-06-30T14:00:00Z");
        let (d, f) = Instant::parse_okf("2026-06-30").unwrap();
        assert_eq!(f, TimestampForm::DateOnly);
        assert_eq!(d.to_rfc3339(), "2026-06-30T00:00:00Z");
        let (o, _) = Instant::parse_okf("2026-06-30T16:00:00+02:00").unwrap();
        assert_eq!(o, t);
        let (fr, _) = Instant::parse_okf("2026-06-30T14:00:00.5Z").unwrap();
        assert_eq!(fr.nanos, 500_000_000);
    }

    #[test]
    fn invalid() {
        assert_eq!(
            Instant::parse_okf("2026-06-30T14:00:00"),
            Err(TimestampError::NoOffset)
        );
        assert_eq!(
            Instant::parse_okf("2026-02-30"),
            Err(TimestampError::Malformed)
        );
        assert_eq!(
            Instant::parse_okf("next tuesday"),
            Err(TimestampError::Malformed)
        );
        assert_eq!(Instant::parse_okf(""), Err(TimestampError::Empty));
        assert!(Instant::parse_lenient("2026-06-30T14:00:00").is_some());
    }

    #[test]
    fn roundtrip_days() {
        for days in [-800_000i64, -1, 0, 1, 19_000, 20_000, 2_000_000] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert!(is_iso_date("2024-02-29"));
        assert!(!is_iso_date("2023-02-29"));
    }
}
