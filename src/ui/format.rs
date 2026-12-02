//! Small formatters for human-readable values.

/// Placeholder shown for unknown values.
pub const MISSING: &str = "—";

/// The value, or [`MISSING`] when it is unknown.
pub fn optional(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| MISSING.into())
}

/// Format a byte count with binary units: `512 B`, `1.50 KiB`, `2.00 GiB`.
///
/// Binary units match how block devices and partitions are sized; throughput
/// figures elsewhere use decimal MB/s instead, as storage vendors do.
pub fn bytes(value: u64) -> String {
    if value < 1024 {
        return format!("{value} B");
    }
    let mut value = value as f64;
    let mut unit = "B";
    for candidate in ["KiB", "MiB", "GiB", "TiB", "PiB"] {
        value /= 1024.0;
        unit = candidate;
        if value < 1024.0 {
            break;
        }
    }
    format!("{value:.2} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_binary_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.50 KiB");
        assert_eq!(bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
        assert_eq!(optional(&None), MISSING);
    }
}
