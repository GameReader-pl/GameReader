//! Ties the typewriter matcher's idle window to the OCR capture cadence.
//!
//! While a line is still being typed, every capture tick reads a longer
//! prefix. Once one full tick passes with no growth, the line has stopped
//! growing, so waiting a fixed 900 ms at a 250 ms tick only adds latency to
//! short lines that are also the start of longer pack entries
//! (`Hej, Jung!` / `Hej, Jung! Zobacz!`).

use std::time::Duration;

use super::TypewriterConfig;

/// Lower bound for the cadence-derived idle window. Keeps at least ~2.5 ticks
/// of slack at the fastest allowed capture interval (100 ms), so one slow
/// OCR pass cannot finalize a line that is still growing.
const MIN_FINALIZE_AFTER_IDLE: Duration = Duration::from_millis(250);

impl TypewriterConfig {
    /// Builds a config whose `finalize_after_idle` follows the session's base
    /// capture interval: 1.5 ticks, clamped between 250 ms and the
    /// [`TypewriterConfig::default`] window (900 ms), so a slower cadence is
    /// never finalized later than before.
    ///
    /// The half tick of slack covers the OCR work that delays each tick past
    /// its nominal interval (captures land ~`interval + 20 ms` apart).
    #[must_use]
    pub fn for_capture_interval(match_threshold: f64, capture_interval: Duration) -> Self {
        let defaults = Self::default();
        let idle = capture_interval.saturating_mul(3) / 2;
        Self {
            match_threshold,
            finalize_after_idle: idle.clamp(MIN_FINALIZE_AFTER_IDLE, defaults.finalize_after_idle),
            ..defaults
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use serde_json::json;

    use super::*;
    use crate::{DetectedSubtitle, MatchOutcome, SubtitlesFile, TypewriterMatcher};

    fn idle_for(interval_ms: u64) -> Duration {
        TypewriterConfig::for_capture_interval(0.85, Duration::from_millis(interval_ms))
            .finalize_after_idle
    }

    #[test]
    fn idle_window_is_one_and_a_half_ticks() {
        assert_eq!(idle_for(250), Duration::from_millis(375));
        assert_eq!(idle_for(500), Duration::from_millis(750));
    }

    #[test]
    fn idle_window_is_clamped() {
        assert_eq!(idle_for(100), MIN_FINALIZE_AFTER_IDLE);
        assert_eq!(
            idle_for(1000),
            TypewriterConfig::default().finalize_after_idle,
            "a slow cadence must never finalize later than the fixed default"
        );
    }

    #[test]
    fn keeps_threshold_and_other_defaults() {
        let config = TypewriterConfig::for_capture_interval(0.9, Duration::from_millis(250));
        let defaults = TypewriterConfig::default();
        assert_eq!(config.match_threshold, 0.9);
        assert_eq!(config.min_needle_chars, defaults.min_needle_chars);
        assert_eq!(config.rival_margin, defaults.rival_margin);
        assert_eq!(
            config.fired_reset_after_idle,
            defaults.fired_reset_after_idle
        );
    }

    /// Regression for the Carpe Diem session: an exact short line that also
    /// starts longer entries cannot fire early, so it waits for the idle
    /// deadline — which must follow the capture tick instead of 900 ms.
    #[test]
    fn ambiguous_short_line_finalizes_one_and_a_half_ticks_after_reading() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Hej, Jung!" },
                { "id": "long", "text": "Hej, Jung! Zobacz!" },
                { "id": "longer", "text": "Hej, Jung! Pasowałoby ci w tym." }
            ]
        }))
        .expect("fixture parses");
        let config = TypewriterConfig::for_capture_interval(0.85, Duration::from_millis(250));
        let mut matcher = TypewriterMatcher::with_config(config);
        let now = Instant::now();

        let first = matcher.on_text(
            &subtitles,
            &DetectedSubtitle::new("Hej, Jung!".to_owned(), 1.0),
            now,
        );
        assert_eq!(first.outcome, MatchOutcome::Pending);

        let deadline = matcher
            .poll_deadline()
            .expect("pending line has a deadline");
        assert_eq!(deadline - now, Duration::from_millis(375));
        let (result, _) = matcher
            .on_deadline(&subtitles, deadline)
            .expect("deadline finalizes the pending line");
        assert!(
            matches!(&result.outcome, MatchOutcome::Match { id, .. } if id.as_str() == "short"),
            "expected the exact short entry, got {:?}",
            result.outcome
        );
    }
}
