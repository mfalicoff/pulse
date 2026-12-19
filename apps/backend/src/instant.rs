//! Instants in the API: UTC, RFC 3339 with a `Z` (`contracts/README.md`), from the Unix milliseconds the database
//! stores ([`crate::db::now_ms`]).

/// `ms` (Unix milliseconds, UTC) as `YYYY-MM-DDTHH:MM:SSZ`. Milliseconds are dropped.
pub fn rfc3339(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The local date (`YYYY-MM-DD`) of the instant `ms` (Unix milliseconds, UTC) at `utc_offset_min` minutes east of UTC.
pub fn local_date(ms: i64, utc_offset_min: i64) -> String {
    let local_ms = ms.saturating_add(utc_offset_min.saturating_mul(60_000));
    let (year, month, day) = civil_from_days(local_ms.div_euclid(86_400_000));
    format!("{year:04}-{month:02}-{day:02}")
}

/// Parses an RFC 3339 instant (`2026-03-02T06:15:00Z`, or with an offset such as `+01:00`) as Unix milliseconds, UTC.
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp_millis())
}

/// The proleptic Gregorian date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_instants() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400_999), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_772_432_100_000), "2026-03-02T06:15:00Z");
        assert_eq!(rfc3339(4_102_444_799_000), "2099-12-31T23:59:59Z");
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn local_dates_follow_the_offset() {
        // 2026-03-02T06:15:00Z
        let ms = 1_772_432_100_000;
        assert_eq!(local_date(ms, 0), "2026-03-02");
        assert_eq!(local_date(ms, -7 * 60), "2026-03-01");
        assert_eq!(local_date(ms, 14 * 60), "2026-03-02");
        assert_eq!(local_date(ms + 18 * 3_600_000, 60), "2026-03-03");
    }

    #[test]
    fn parses_rfc3339_instants() {
        assert_eq!(parse_rfc3339("2026-03-02T06:15:00Z"), Some(1_772_432_100_000));
        assert_eq!(parse_rfc3339("2026-03-02T07:15:00.250+01:00"), Some(1_772_432_100_250));
        assert_eq!(parse_rfc3339("2026-03-02"), None);
        assert_eq!(parse_rfc3339("yesterday"), None);
    }
}
