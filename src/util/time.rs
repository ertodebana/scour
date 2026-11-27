//! Time helpers: relative ages, coarse durations and absolute timestamps.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Coarse duration label such as `3d 4h`, `12m 30s`, `900ms`.
pub fn humanize_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 86_400 {
        let days = secs / 86_400;
        let hours = (secs % 86_400) / 3600;
        if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        }
    } else if secs >= 3600 {
        let hours = secs / 3600;
        let minutes = (secs % 3600) / 60;
        if minutes > 0 {
            format!("{hours}h {minutes}m")
        } else {
            format!("{hours}h")
        }
    } else if secs >= 60 {
        let minutes = secs / 60;
        let seconds = secs % 60;
        if seconds > 0 && minutes < 10 {
            format!("{minutes}m {seconds}s")
        } else {
            format!("{minutes}m")
        }
    } else if secs >= 1 {
        format!("{secs}s")
    } else {
        format!("{}ms", d.as_millis())
    }
}

/// Relative age of a timestamp, e.g. `3d ago`, `1y 2mo ago`, `just now`.
pub fn age_text(time: SystemTime, now: SystemTime) -> String {
    let secs = now
        .duration_since(time)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        format!("{m}m ago")
    } else if secs < 86_400 {
        let h = secs / 3600;
        format!("{h}h ago")
    } else if secs < 86_400 * 30 {
        let d = secs / 86_400;
        format!("{d}d ago")
    } else if secs < 86_400 * 365 {
        let mo = secs / (86_400 * 30);
        format!("{mo}mo ago")
    } else {
        let y = secs / (86_400 * 365);
        let mo = (secs % (86_400 * 365)) / (86_400 * 30);
        if mo > 0 {
            format!("{y}y {mo}mo ago")
        } else {
            format!("{y}y ago")
        }
    }
}

/// Absolute timestamp rendered as `YYYY-MM-DD HH:MM:SS` in UTC.
pub fn format_datetime(time: SystemTime) -> String {
    let secs = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

/// Convert a count of days since the Unix epoch into a civil (y, m, d) date.
/// Implementation of Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Absolute timestamp without seconds, e.g. `2024-03-11 09:22`.
pub fn format_datetime_short(time: SystemTime) -> String {
    let full = format_datetime(time);
    if full.len() >= 16 {
        full[..16].to_string()
    } else {
        full
    }
}

/// Days elapsed since the given timestamp, used by age based filters.
pub fn days_since(time: SystemTime, now: SystemTime) -> u64 {
    now.duration_since(time)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_conversion() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn duration_labels() {
        assert_eq!(humanize_duration(Duration::from_secs(45)), "45s");
        assert_eq!(humanize_duration(Duration::from_secs(90)), "1m 30s");
        assert_eq!(humanize_duration(Duration::from_secs(3 * 3600)), "3h");
        assert_eq!(humanize_duration(Duration::from_secs(3 * 86_400 + 4 * 3600)), "3d 4h");
    }

    #[test]
    fn age_labels() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let two_days = UNIX_EPOCH + Duration::from_secs(1_000_000 - 2 * 86_400);
        assert_eq!(age_text(two_days, now), "2d ago");
    }
}
