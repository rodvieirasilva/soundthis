use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the current wall clock time as nanoseconds since the Unix epoch.
pub fn now_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

/// Formats nanoseconds since the Unix epoch as an RFC 3339 UTC timestamp with millisecond precision.
pub fn format_rfc3339_millis_from_nanos(unix_nanos: u128) -> String {
    format_rfc3339_millis(unix_nanos / 1_000_000)
}

/// Formats milliseconds since the Unix epoch as an RFC 3339 UTC timestamp (e.g. `2026-12-28T00:00:00.000Z`).
pub fn format_rfc3339_millis(unix_millis: u128) -> String {
    let total_seconds = unix_millis / 1000;
    let millis = unix_millis % 1000;
    let days = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;

    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Converts days since 1970-01-01 to `(year, month, day)` using Howard Hinnant's civil-from-days algorithm.
pub fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let year = y + i64::from(m <= 2);
    (year, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_epoch() {
        assert_eq!(format_rfc3339_millis(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_rfc3339_millis_from_nanos(1_000_000_123),
            "1970-01-01T00:00:01.000Z"
        );
    }

    #[test]
    fn formats_known_timestamps() {
        assert_eq!(
            format_rfc3339_millis(1_700_000_000_000),
            "2023-11-14T22:13:20.000Z"
        );
        assert_eq!(
            format_rfc3339_millis(1_700_000_000_456),
            "2023-11-14T22:13:20.456Z"
        );
        // Leap day
        let leap = 1_709_164_800_000u128; // 2024-02-29T00:00:00Z
        assert_eq!(format_rfc3339_millis(leap), "2024-02-29T00:00:00.000Z");
    }

    #[test]
    fn civil_dates_match_known_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}
