use crate::settings::{OcrSettings, PackOcrOverrides};

/// Merges a global [`OcrSettings`] with optional [`PackOcrOverrides`] into
/// the effective settings used by the runtime.
///
/// Each field is taken from `overrides` if it is `Some`, otherwise from `global`.
/// Called once at session start (and again on `update_settings`).
///
/// **Invariant.** `backoff_max_interval_ms` remains `≥ capture_interval` after
/// merging so the effective settings remain internally consistent.
/// Merges a global [`OcrSettings`] with optional [`PackOcrOverrides`] into
/// the effective settings used by the runtime.
///
/// Each field is taken from `overrides` if it is `Some`, otherwise from `global`.
/// Called once at session start (and again on `update_settings`).
///
/// **Invariant.** `backoff_max_interval_ms` remains `≥ capture_interval` after
/// merging so the effective settings remain internally consistent.
#[must_use]
pub fn effective(global: &OcrSettings, overrides: Option<&PackOcrOverrides>) -> OcrSettings {
    let Some(overrides) = overrides else {
        return global.clone();
    };
    let capture_interval = overrides
        .capture_interval
        .unwrap_or(global.capture_interval);
    let adaptive_capture = overrides
        .adaptive_capture
        .unwrap_or(global.adaptive_capture);
    let backoff_after_quiet_ticks = overrides
        .backoff_after_quiet_ticks
        .unwrap_or(global.backoff_after_quiet_ticks);
    let match_strategy = overrides.match_strategy.unwrap_or(global.match_strategy);
    let hold_skip_detection = overrides
        .hold_skip_detection
        .unwrap_or(global.hold_skip_detection);
    let hold_redetect_ticks = overrides
        .hold_redetect_ticks
        .unwrap_or(global.hold_redetect_ticks);
    let backoff_max_interval_ms = overrides
        .backoff_max_interval_ms
        .unwrap_or(global.backoff_max_interval_ms)
        .max(capture_interval);
    let confidence_threshold = overrides
        .confidence_threshold
        .unwrap_or(global.confidence_threshold);
    let min_text_length = overrides.min_text_length.unwrap_or(global.min_text_length);
    let emission_similarity = overrides
        .emission_similarity
        .unwrap_or(global.emission_similarity);
    let stable_frames = overrides.stable_frames.unwrap_or(global.stable_frames);
    OcrSettings {
        capture_interval,
        adaptive_capture,
        backoff_after_quiet_ticks,
        backoff_max_interval_ms,
        hold_skip_detection,
        hold_redetect_ticks,
        match_strategy,
        confidence_threshold,
        min_text_length,
        emission_similarity,
        stable_frames,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MatchStrategy;

    #[test]
    fn no_overrides_returns_global() {
        let g = OcrSettings::default();
        let e = effective(&g, None);
        assert_eq!(e, g);
    }

    #[test]
    fn partial_overrides_take_precedence() {
        let g = OcrSettings::default();
        let ov = PackOcrOverrides {
            capture_interval: Some(250),
            ..Default::default()
        };
        let e = effective(&g, Some(&ov));
        assert_eq!(e.capture_interval, 250);
        assert_eq!(e.confidence_threshold, g.confidence_threshold);
    }

    #[test]
    fn adaptive_capture_override_takes_precedence() {
        let global = OcrSettings {
            adaptive_capture: true,
            ..OcrSettings::default()
        };
        let ov = PackOcrOverrides {
            adaptive_capture: Some(false),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert!(!e.adaptive_capture);
    }

    #[test]
    fn match_strategy_override_takes_precedence() {
        let global = OcrSettings::default();
        let overrides = PackOcrOverrides {
            match_strategy: Some(MatchStrategy::Typewriter),
            ..Default::default()
        };
        let effective = effective(&global, Some(&overrides));
        assert_eq!(effective.match_strategy, MatchStrategy::Typewriter);
    }

    #[test]
    fn backoff_max_is_widened_when_capture_interval_grows() {
        // Global default: capture=250, backoff_max=500. Pack bumps capture to 800.
        let global = OcrSettings::default();
        let ov = PackOcrOverrides {
            capture_interval: Some(800),
            adaptive_capture: Some(true),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert_eq!(e.capture_interval, 800);
        assert!(e.adaptive_capture);
        assert!(
            e.backoff_max_interval_ms >= e.capture_interval,
            "backoff_max {} must be >= capture {}",
            e.backoff_max_interval_ms,
            e.capture_interval
        );
        assert_eq!(e.backoff_max_interval_ms, 800);
        e.validate().expect("backoff invariant holds");
    }

    #[test]
    fn backoff_max_is_widened_when_adaptive_capture_is_off() {
        let global = OcrSettings {
            capture_interval: 250,
            backoff_max_interval_ms: 500,
            adaptive_capture: false,
            ..OcrSettings::default()
        };
        let ov = PackOcrOverrides {
            capture_interval: Some(800),
            adaptive_capture: Some(false),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert_eq!(e.backoff_max_interval_ms, 800);
    }

    #[test]
    fn backoff_after_quiet_ticks_override_takes_precedence() {
        let global = OcrSettings::default();
        let ov = PackOcrOverrides {
            backoff_after_quiet_ticks: Some(60),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert_eq!(e.backoff_after_quiet_ticks, 60);
    }

    #[test]
    fn backoff_max_override_is_widened_to_capture_interval() {
        let global = OcrSettings::default();
        let ov = PackOcrOverrides {
            capture_interval: Some(400),
            backoff_max_interval_ms: Some(350),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert_eq!(e.capture_interval, 400);
        assert_eq!(e.backoff_max_interval_ms, 400);
    }

    #[test]
    fn quality_field_overrides_take_precedence() {
        let global = OcrSettings::default();
        let ov = PackOcrOverrides {
            confidence_threshold: Some(0.9),
            min_text_length: Some(5),
            emission_similarity: Some(0.7),
            stable_frames: Some(3),
            ..Default::default()
        };
        let e = effective(&global, Some(&ov));
        assert_eq!(e.confidence_threshold, 0.9);
        assert_eq!(e.min_text_length, 5);
        assert_eq!(e.emission_similarity, 0.7);
        assert_eq!(e.stable_frames, 3);
    }
}
