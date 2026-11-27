//! Human-friendly formatting helpers for sizes, counts and durations.

/// Compact size label, e.g. `4.2G`, `912M`, `0B`.
pub fn format_bytes_short(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{:.0}{}", value, UNITS[unit])
    } else {
        format!("{:.1}{}", value, UNITS[unit])
    }
}

/// Binary size label, e.g. `4.2 GiB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{:.0} {}", value, UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

/// Size label with the exact byte count appended.
pub fn format_bytes_exact(bytes: u64) -> String {
    format!("{}  ({})", format_bytes(bytes), format_count(bytes))
}

/// Thousands-separated integer, e.g. `1,204,883`.
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let bytes = digits.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// Percentage of `total` represented by `part`, e.g. `12.4%`.
pub fn format_percent(part: u64, total: u64) -> String {
    if total == 0 {
        return "0.0%".to_string();
    }
    let pct = (part as f64) * 100.0 / (total as f64);
    if pct > 0.0 && pct < 0.1 {
        "<0.1%".to_string()
    } else {
        format!("{pct:.1}%")
    }
}

/// Parse a human size such as `10M`, `1.5G`, `512K`, `2GiB`, `1024` into bytes.
pub fn parse_size(input: &str) -> Option<u64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut digits = String::new();
    let mut suffix = String::new();
    let mut seen_digit = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            if !seen_digit && ch == '.' {
                return None;
            }
            digits.push(ch);
            seen_digit = true;
        } else if ch.is_ascii_alphabetic() {
            suffix.push(ch);
        } else if ch.is_whitespace() {
            continue;
        } else {
            return None;
        }
    }
    if digits.is_empty() {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    if value < 0.0 {
        return None;
    }
    let suffix = suffix.to_ascii_lowercase();
    let multiplier: u64 = match suffix.as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        "t" | "tb" | "tib" => 1024u64 * 1024 * 1024 * 1024,
        "p" | "pb" | "pib" => 1024u64 * 1024 * 1024 * 1024 * 1024,
        _ => return None,
    };
    Some((value * multiplier as f64) as u64)
}

/// Truncate a string to `width` display columns, appending an ellipsis when cut.
pub fn truncate_columns(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(width - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sizes_scale_by_1024() {
        assert_eq!(format_bytes_short(0), "0B");
        assert_eq!(format_bytes_short(1023), "1023B");
        assert_eq!(format_bytes_short(1024), "1.0K");
        assert_eq!(format_bytes_short(1536), "1.5K");
        assert_eq!(format_bytes_short(1024 * 1024 * 4), "4.0M");
    }

    #[test]
    fn long_sizes_use_binary_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024 * 1024 * 4), "4.0 MiB");
    }

    #[test]
    fn counts_are_grouped() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1,000");
        assert_eq!(format_count(1_204_883), "1,204,883");
    }

    #[test]
    fn parses_size_suffixes() {
        assert_eq!(parse_size("1024"), Some(1024));
        assert_eq!(parse_size("10M"), Some(10 * 1024 * 1024));
        assert_eq!(parse_size("1.5G"), Some(1_610_612_736));
        assert_eq!(parse_size("2GiB"), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("abc"), None);
    }

    #[test]
    fn percentages_guard_against_zero_total() {
        assert_eq!(format_percent(1, 0), "0.0%");
        assert_eq!(format_percent(1, 4), "25.0%");
        assert_eq!(format_percent(1, 100_000), "<0.1%");
    }

    #[test]
    fn truncates_by_characters() {
        assert_eq!(truncate_columns("abcdef", 4), "abc…");
        assert_eq!(truncate_columns("abc", 5), "abc");
    }
}
