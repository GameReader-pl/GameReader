//! Small helpers shared by the SQLite repositories.

/// Truncate the sub-millisecond precision to match the legacy
/// 24-character `YYYY-MM-DDTHH:MM:SS.mmmZ` shape the old SQLite schema used.
/// RFC3339 preserves microsecond/nanosecond digits when the system clock
/// offers them, so slice to exactly three fractional digits and append the
/// trailing `Z`.
pub(crate) fn now_rfc3339() -> String {
    let raw = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    if let Some((head, frac)) = raw.split_once('.') {
        // Strip every non-digit prefix off the head (preserves `T`-separated
        // forms from any future formatter change) and reduce the fractional
        // digits to at most three. There is no timezone suffix on a UTC
        // Rfc3339 timestamp, so we append `Z` ourselves.
        let head = head.trim_end_matches(|c: char| !c.is_ascii_digit());
        let truncated: String = frac.chars().take(3).collect();
        format!("{head}.{truncated}Z")
    } else {
        raw
    }
}
