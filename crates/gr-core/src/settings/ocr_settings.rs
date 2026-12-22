use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;
use crate::settings::match_strategy::MatchStrategy;

/// Global OCR pipeline settings. Mirrors the layout documented in
/// `gr-core/AGENTS.md`. Capture-interval bounds are exposed as associated
/// constants so the pack-level override validator references the same range.
///
/// The `#[serde(default = …)]` fields are the pre-OCR CPU-reduction gates;
/// legacy configs without them deserialize to the defaults (gates on).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct OcrSettings {
    /// Capture tick in milliseconds (`100..=1000`). Backoff ceilings stay
    /// ≥ this value (see [`crate::effective_ocr_settings::effective`]).
    pub capture_interval: u16,
    /// Minimum recognition confidence in `[0.0, 1.0]`. Detections below
    /// this are discarded before matching.
    pub confidence_threshold: f32,
    /// Minimum recognised text length (`1..=64`). Shorter strings are
    /// discarded as OCR noise.
    pub min_text_length: u8,
    /// Normalized similarity in `[0.0, 1.0]` above which a new detection is
    /// considered stable enough to emit (debouncer).
    pub emission_similarity: f32,
    /// Consecutive frames a subtitle must repeat before the FSM emits it.
    /// `0` (the default) emits on the **first** detection — the lowest-latency
    /// setting. Raise it (max 5) only if a specific game fades text in and a
    /// one-frame misread causes wrong-clip playback.
    pub stable_frames: u8,
    /// Back off the capture tick while every ROI is quiet (nothing changed, no
    /// subtitle held); snaps back to `capture_interval` on the first change.
    #[serde(default = "default_adaptive_capture")]
    pub adaptive_capture: bool,
    /// Consecutive all-quiet ticks (scaled by ROI count) before one backoff
    /// step (interval doubles, capped at `backoff_max_interval_ms`).
    #[serde(default = "default_backoff_after_quiet_ticks")]
    pub backoff_after_quiet_ticks: u16,
    /// Ceiling for the backed-off capture interval. Kept ≤ 500 ms by default
    /// so even a very short subtitle (~1 s on screen) always lands on a tick.
    #[serde(default = "default_backoff_max_interval_ms")]
    pub backoff_max_interval_ms: u16,
    /// Skip the detection model on ticks where the whole ROI still carries the
    /// same ink as the frame detection last ran on — a subtitle held on screen
    /// then costs a pixel scan per tick instead of a DB pass.
    ///
    /// This does **not** slow sampling down: the capture tick is unchanged, so
    /// every frame examined with this off is still examined with it on. Turn it
    /// off to make detection unconditional.
    #[serde(default = "default_hold_skip_detection")]
    pub hold_skip_detection: bool,
    /// Consecutive hold-skips allowed before a real detection is forced. The
    /// backstop for anything the ink fingerprint fails to notice: at the 250 ms
    /// default tick, `3` means a full detection at least every ~1 s.
    #[serde(default = "default_hold_redetect_ticks")]
    pub hold_redetect_ticks: u16,
    /// User-facing matcher strategy (OCR-side; HOOK uses [`crate::HookMatchStrategy`]).
    #[serde(default)]
    pub match_strategy: MatchStrategy,
}

pub const MIN_TEXT_LENGTH_MIN: u8 = 1;
pub const MIN_TEXT_LENGTH_MAX: u8 = 64;
pub const STABLE_FRAMES_MIN: u8 = 0;
pub const STABLE_FRAMES_MAX: u8 = 5;

fn default_adaptive_capture() -> bool {
    true
}
fn default_backoff_after_quiet_ticks() -> u16 {
    12
}
fn default_backoff_max_interval_ms() -> u16 {
    500
}
fn default_hold_skip_detection() -> bool {
    true
}
fn default_hold_redetect_ticks() -> u16 {
    3
}

impl OcrSettings {
    /// Lower bound for [`Self::capture_interval`].
    pub const CAPTURE_INTERVAL_MIN: u16 = 100;
    /// Upper bound for [`Self::capture_interval`].
    pub const CAPTURE_INTERVAL_MAX: u16 = 1000;
    /// Lower bound for [`Self::backoff_after_quiet_ticks`].
    pub const BACKOFF_AFTER_QUIET_TICKS_MIN: u16 = 1;
    /// Upper bound for [`Self::backoff_after_quiet_ticks`].
    pub const BACKOFF_AFTER_QUIET_TICKS_MAX: u16 = 600;
    /// Lower bound for [`Self::backoff_max_interval_ms`].
    pub const BACKOFF_MAX_INTERVAL_MIN: u16 = 100;
    /// Upper bound for [`Self::backoff_max_interval_ms`].
    pub const BACKOFF_MAX_INTERVAL_MAX: u16 = 5000;
    /// Lower bound for [`Self::hold_redetect_ticks`]. Never `0`: the field is
    /// the safety backstop, and turning the gate off is what
    /// `hold_skip_detection` is for.
    pub const HOLD_REDETECT_TICKS_MIN: u16 = 1;
    /// Upper bound for [`Self::hold_redetect_ticks`].
    pub const HOLD_REDETECT_TICKS_MAX: u16 = 40;

    /// Validates every range-bound field and the
    /// `backoff_max_interval_ms ≥ capture_interval` invariant. Returns the
    /// first violation as a [`SettingsError`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !(Self::CAPTURE_INTERVAL_MIN..=Self::CAPTURE_INTERVAL_MAX)
            .contains(&self.capture_interval)
        {
            return Err(SettingsError::CaptureIntervalOutOfRange {
                value: self.capture_interval,
            });
        }
        if !(0.0..=1.0).contains(&self.confidence_threshold) {
            return Err(SettingsError::ConfidenceThresholdOutOfRange {
                value: self.confidence_threshold,
            });
        }
        if !(MIN_TEXT_LENGTH_MIN..=MIN_TEXT_LENGTH_MAX).contains(&self.min_text_length) {
            return Err(SettingsError::MinTextLengthOutOfRange {
                value: self.min_text_length,
            });
        }
        if !(0.0..=1.0).contains(&self.emission_similarity) {
            return Err(SettingsError::EmissionSimilarityOutOfRange {
                value: self.emission_similarity,
            });
        }
        if !(STABLE_FRAMES_MIN..=STABLE_FRAMES_MAX).contains(&self.stable_frames) {
            return Err(SettingsError::StableFramesOutOfRange {
                value: self.stable_frames,
            });
        }
        if !(Self::HOLD_REDETECT_TICKS_MIN..=Self::HOLD_REDETECT_TICKS_MAX)
            .contains(&self.hold_redetect_ticks)
        {
            return Err(SettingsError::HoldRedetectTicksOutOfRange {
                value: self.hold_redetect_ticks,
            });
        }
        if !(Self::BACKOFF_AFTER_QUIET_TICKS_MIN..=Self::BACKOFF_AFTER_QUIET_TICKS_MAX)
            .contains(&self.backoff_after_quiet_ticks)
        {
            return Err(SettingsError::BackoffAfterQuietTicksOutOfRange {
                value: self.backoff_after_quiet_ticks,
            });
        }
        if !(Self::BACKOFF_MAX_INTERVAL_MIN..=Self::BACKOFF_MAX_INTERVAL_MAX)
            .contains(&self.backoff_max_interval_ms)
        {
            return Err(SettingsError::BackoffMaxIntervalOutOfRange {
                value: self.backoff_max_interval_ms,
            });
        }
        if self.adaptive_capture && self.backoff_max_interval_ms < self.capture_interval {
            return Err(SettingsError::Constraint(format!(
                "backoff_max_interval_ms {} must be >= capture_interval {}",
                self.backoff_max_interval_ms, self.capture_interval
            )));
        }
        Ok(())
    }
}

impl Default for OcrSettings {
    fn default() -> Self {
        Self {
            capture_interval: 250,
            confidence_threshold: 0.85,
            min_text_length: 2,
            emission_similarity: 0.85,
            stable_frames: 0,
            adaptive_capture: default_adaptive_capture(),
            backoff_after_quiet_ticks: default_backoff_after_quiet_ticks(),
            backoff_max_interval_ms: default_backoff_max_interval_ms(),
            hold_skip_detection: default_hold_skip_detection(),
            hold_redetect_ticks: default_hold_redetect_ticks(),
            match_strategy: MatchStrategy::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_confidence_threshold_is_point_eight_five() {
        let settings = OcrSettings::default();
        assert_eq!(settings.confidence_threshold, 0.85);
        settings.validate().expect("defaults validate");
    }

    #[test]
    fn legacy_json_without_gate_fields_deserializes_with_defaults() {
        let legacy = r#"{
            "capture_interval": 250,
            "confidence_threshold": 0.85,
            "min_text_length": 2,
            "emission_similarity": 0.85,
            "stable_frames": 0
        }"#;
        let s: OcrSettings = serde_json::from_str(legacy).expect("legacy json");
        assert!(s.adaptive_capture);
        assert_eq!(s.backoff_max_interval_ms, 500);
        assert!(s.hold_skip_detection, "the hold gate is on by default");
        assert_eq!(s.hold_redetect_ticks, 3);
        s.validate().expect("defaults validate");
    }

    #[test]
    fn validate_rejects_out_of_range_backoff_fields() {
        // A persisted blob with an out-of-range backoff field must fail
        // load-time validation, mirroring `PackOcrOverrides::validate` — the
        // two validators had drifted, letting e.g. `backoff_max_interval_ms:
        // 65535` pass and back adaptive capture off to a ~65s tick.
        let s = OcrSettings {
            backoff_after_quiet_ticks: OcrSettings::BACKOFF_AFTER_QUIET_TICKS_MAX + 1,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
        let s = OcrSettings {
            backoff_after_quiet_ticks: 0,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
        let s = OcrSettings {
            backoff_max_interval_ms: 65535,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
        let s = OcrSettings {
            backoff_max_interval_ms: OcrSettings::BACKOFF_MAX_INTERVAL_MIN - 1,
            capture_interval: OcrSettings::CAPTURE_INTERVAL_MIN,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn validate_rejects_a_zero_hold_redetect_budget() {
        // `0` would mean "never force a detection", which is what the toggle is
        // for — the budget itself is the safety backstop and must stay positive.
        let s = OcrSettings {
            hold_redetect_ticks: 0,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
        let s = OcrSettings {
            hold_redetect_ticks: OcrSettings::HOLD_REDETECT_TICKS_MAX + 1,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn legacy_json_using_use_preset_settings_key_drops_it() {
        // The old per-category `use_preset_settings` boolean lives on
        // `SystemSettings` now; an old blob carrying the OCR-side copy must
        // still deserialize (serde silently drops unknown fields).
        let legacy = r#"{
            "capture_interval": 250,
            "confidence_threshold": 0.6,
            "min_text_length": 2,
            "emission_similarity": 0.85,
            "stable_frames": 0,
            "use_preset_settings": false
        }"#;
        let s: OcrSettings = serde_json::from_str(legacy).expect("legacy json");
        s.validate().expect("legacy blob validates");
    }

    #[test]
    fn validate_rejects_backoff_max_below_capture_interval() {
        let s = OcrSettings {
            capture_interval: 600,
            backoff_max_interval_ms: 500,
            ..OcrSettings::default()
        };
        assert!(s.validate().is_err());
        let s = OcrSettings {
            adaptive_capture: false,
            ..s
        };
        s.validate().expect("backoff bound ignored when disabled");
    }

    #[test]
    fn match_strategy_defaults_to_whole_text() {
        assert_eq!(
            OcrSettings::default().match_strategy,
            MatchStrategy::WholeText
        );
    }

    #[test]
    fn legacy_json_without_match_strategy_deserializes_with_default() {
        let legacy = r#"{
            "capture_interval": 250,
            "confidence_threshold": 0.6,
            "min_text_length": 2,
            "emission_similarity": 0.85,
            "stable_frames": 0
        }"#;
        let s: OcrSettings = serde_json::from_str(legacy).expect("legacy json");
        assert_eq!(s.match_strategy, MatchStrategy::WholeText);
    }

    #[test]
    fn match_strategy_serializes_lowercase_and_roundtrips() {
        let s = OcrSettings {
            match_strategy: MatchStrategy::Typewriter,
            ..OcrSettings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains("\"match_strategy\":\"typewriter\""),
            "got: {json}"
        );
        let back: OcrSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn capture_interval_bounds_are_shared_with_pack_overrides() {
        assert_eq!(OcrSettings::CAPTURE_INTERVAL_MIN, 100);
        assert_eq!(OcrSettings::CAPTURE_INTERVAL_MAX, 1000);
    }
}
