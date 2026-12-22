use time::macros::format_description;
use time::OffsetDateTime;

/// Current UTC time as RFC3339 with **fixed** millisecond precision, e.g.
/// `2026-07-11T12:34:56.789Z`.
///
/// The fixed width matters: it is the single timestamp format used for every
/// app-supplied timestamp across the workspace, it matches the DB-generated
/// `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` defaults byte-for-byte, and — unlike
/// the `time` crate's variable-precision `Rfc3339` — it sorts correctly under
/// lexicographic `ORDER BY` even across rows written at different sub-second
/// values. `gr-core` deliberately stays free of `time`, so this helper lives
/// here and is reused by `gr-tauri`.
pub fn now_rfc3339() -> String {
    let format =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    OffsetDateTime::now_utc()
        .format(&format)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_fixed_width_millisecond_rfc3339() {
        let ts = now_rfc3339();

        // e.g. "2026-07-11T12:34:56.789Z" — fixed width, always ends in "Z".
        assert_eq!(ts.len(), "2026-07-11T12:34:56.789Z".len());
        assert!(ts.ends_with('Z'));
        assert_eq!(ts.as_bytes()[4], b'-');
        assert_eq!(ts.as_bytes()[7], b'-');
        assert_eq!(ts.as_bytes()[10], b'T');
        assert_eq!(ts.as_bytes()[13], b':');
        assert_eq!(ts.as_bytes()[16], b':');
        assert_eq!(ts.as_bytes()[19], b'.');
    }

    #[test]
    fn sorts_lexicographically_with_real_time_order() {
        let first = now_rfc3339();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let second = now_rfc3339();

        assert!(second >= first, "expected {second:?} >= {first:?}");
    }
}
