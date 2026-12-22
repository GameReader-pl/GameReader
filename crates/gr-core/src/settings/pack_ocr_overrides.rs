use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::ocr_settings::{
    OcrSettings, MIN_TEXT_LENGTH_MAX, MIN_TEXT_LENGTH_MIN, STABLE_FRAMES_MAX, STABLE_FRAMES_MIN,
};

use super::MatchStrategy;

/// Per-pack overrides for OCR-session capture and matching. Every field is
/// `Option<T>` so a pack can override any subset; the runtime merges by
/// `overrides.field.unwrap_or(global.field)` (see
/// [`crate::effective_ocr_settings::effective`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct PackOcrOverrides {
    /// Override for [`OcrSettings::capture_interval`]. Validated against the
    /// same `100..=1000` bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_interval: Option<u16>,
    /// Override for [`OcrSettings::adaptive_capture`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive_capture: Option<bool>,
    /// Consecutive all-quiet ticks before one backoff step (interval doubles,
    /// capped at `backoff_max_interval_ms`). When `None` the global
    /// `OcrSettings.backoff_after_quiet_ticks` is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backoff_after_quiet_ticks: Option<u16>,
    /// Ceiling for the backed-off capture interval. When `None` the global
    /// `OcrSettings.backoff_max_interval_ms` is used; the `effective()` merge
    /// widens the merged ceiling to at least the merged `capture_interval` so
    /// the `≥ capture_interval` invariant always holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backoff_max_interval_ms: Option<u16>,
    /// Override for [`OcrSettings::hold_skip_detection`]. A game whose subtitle
    /// region never settles (animated backdrop behind the text) can turn the
    /// gate off without touching the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_skip_detection: Option<bool>,
    /// Override for [`OcrSettings::hold_redetect_ticks`]. Validated against the
    /// same `1..=40` bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_redetect_ticks: Option<u16>,
    /// Override for [`OcrSettings::match_strategy`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_strategy: Option<MatchStrategy>,
    /// Override for [`OcrSettings::confidence_threshold`]. Validated against
    /// the same `[0.0, 1.0]` bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_threshold: Option<f32>,
    /// Override for [`OcrSettings::min_text_length`]. Validated against the
    /// same bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_text_length: Option<u8>,
    /// Override for [`OcrSettings::emission_similarity`]. Validated against
    /// the same `[0.0, 1.0]` bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_similarity: Option<f32>,
    /// Override for [`OcrSettings::stable_frames`]. Validated against the
    /// same bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_frames: Option<u8>,
}

impl PackOcrOverrides {
    /// Validates each present field against the same bounds as the global
    /// setting, plus the `backoff_max_interval_ms ≥ capture_interval`
    /// invariant when both are set.
    pub fn validate(&self) -> Result<(), crate::settings::error::SettingsError> {
        use crate::settings::error::SettingsError;
        if let Some(interval) = self.capture_interval {
            if !(OcrSettings::CAPTURE_INTERVAL_MIN..=OcrSettings::CAPTURE_INTERVAL_MAX)
                .contains(&interval)
            {
                return Err(SettingsError::CaptureIntervalOutOfRange { value: interval });
            }
        }
        if let Some(ticks) = self.backoff_after_quiet_ticks {
            if !(OcrSettings::BACKOFF_AFTER_QUIET_TICKS_MIN
                ..=OcrSettings::BACKOFF_AFTER_QUIET_TICKS_MAX)
                .contains(&ticks)
            {
                return Err(SettingsError::BackoffAfterQuietTicksOutOfRange { value: ticks });
            }
        }
        if let Some(max) = self.backoff_max_interval_ms {
            if !(OcrSettings::BACKOFF_MAX_INTERVAL_MIN..=OcrSettings::BACKOFF_MAX_INTERVAL_MAX)
                .contains(&max)
            {
                return Err(SettingsError::BackoffMaxIntervalOutOfRange { value: max });
            }
        }
        if let Some(ticks) = self.hold_redetect_ticks {
            if !(OcrSettings::HOLD_REDETECT_TICKS_MIN..=OcrSettings::HOLD_REDETECT_TICKS_MAX)
                .contains(&ticks)
            {
                return Err(SettingsError::HoldRedetectTicksOutOfRange { value: ticks });
            }
        }
        if let (Some(max), Some(interval)) = (self.backoff_max_interval_ms, self.capture_interval) {
            if max < interval {
                return Err(SettingsError::Constraint(format!(
                    "backoff_max_interval_ms {max} must be >= capture_interval {interval}"
                )));
            }
        }
        if let Some(threshold) = self.confidence_threshold {
            if !(0.0..=1.0).contains(&threshold) {
                return Err(SettingsError::ConfidenceThresholdOutOfRange { value: threshold });
            }
        }
        if let Some(len) = self.min_text_length {
            if !(MIN_TEXT_LENGTH_MIN..=MIN_TEXT_LENGTH_MAX).contains(&len) {
                return Err(SettingsError::MinTextLengthOutOfRange { value: len });
            }
        }
        if let Some(similarity) = self.emission_similarity {
            if !(0.0..=1.0).contains(&similarity) {
                return Err(SettingsError::EmissionSimilarityOutOfRange { value: similarity });
            }
        }
        if let Some(frames) = self.stable_frames {
            if !(STABLE_FRAMES_MIN..=STABLE_FRAMES_MAX).contains(&frames) {
                return Err(SettingsError::StableFramesOutOfRange { value: frames });
            }
        }
        Ok(())
    }

    /// `true` when every override field is `None` — the import path skips
    /// persisting empty overrides.
    pub fn is_empty(&self) -> bool {
        self.capture_interval.is_none()
            && self.adaptive_capture.is_none()
            && self.backoff_after_quiet_ticks.is_none()
            && self.backoff_max_interval_ms.is_none()
            && self.hold_skip_detection.is_none()
            && self.hold_redetect_ticks.is_none()
            && self.match_strategy.is_none()
            && self.confidence_threshold.is_none()
            && self.min_text_length.is_none()
            && self.emission_similarity.is_none()
            && self.stable_frames.is_none()
    }

    /// Clears any field that matches the pack author's own value for it —
    /// picking the same tuning the pack already ships with is not a real
    /// override, and storing one would wrongly badge the field "Twoje"
    /// instead of "Z paczki". `author: None` leaves every field as-is.
    pub fn drop_redundant(&mut self, author: Option<&PackOcrOverrides>) {
        let Some(author) = author else { return };
        if self.capture_interval == author.capture_interval {
            self.capture_interval = None;
        }
        if self.adaptive_capture == author.adaptive_capture {
            self.adaptive_capture = None;
        }
        if self.backoff_after_quiet_ticks == author.backoff_after_quiet_ticks {
            self.backoff_after_quiet_ticks = None;
        }
        if self.backoff_max_interval_ms == author.backoff_max_interval_ms {
            self.backoff_max_interval_ms = None;
        }
        if self.hold_skip_detection == author.hold_skip_detection {
            self.hold_skip_detection = None;
        }
        if self.hold_redetect_ticks == author.hold_redetect_ticks {
            self.hold_redetect_ticks = None;
        }
        if self.match_strategy == author.match_strategy {
            self.match_strategy = None;
        }
        if self.confidence_threshold == author.confidence_threshold {
            self.confidence_threshold = None;
        }
        if self.min_text_length == author.min_text_length {
            self.min_text_length = None;
        }
        if self.emission_similarity == author.emission_similarity {
            self.emission_similarity = None;
        }
        if self.stable_frames == author.stable_frames {
            self.stable_frames = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_empty_when_all_fields_none() {
        assert!(PackOcrOverrides::default().is_empty());
    }

    #[test]
    fn is_not_empty_when_any_field_set() {
        assert!(!PackOcrOverrides {
            capture_interval: Some(250),
            ..Default::default()
        }
        .is_empty());
        assert!(!PackOcrOverrides {
            adaptive_capture: Some(true),
            ..Default::default()
        }
        .is_empty());
    }

    #[test]
    fn serde_roundtrip_preserves_all_fields() {
        let original = PackOcrOverrides {
            capture_interval: Some(300),
            adaptive_capture: Some(false),
            backoff_after_quiet_ticks: Some(20),
            backoff_max_interval_ms: Some(800),
            hold_skip_detection: Some(false),
            hold_redetect_ticks: Some(6),
            match_strategy: Some(MatchStrategy::Typewriter),
            confidence_threshold: Some(0.7),
            min_text_length: Some(3),
            emission_similarity: Some(0.9),
            stable_frames: Some(2),
        };
        let json = serde_json::to_string(&original).unwrap();
        let back: PackOcrOverrides = serde_json::from_str(&json).unwrap();
        assert_eq!(back, original);
    }

    #[test]
    fn hold_fields_validate_against_ocr_bounds() {
        PackOcrOverrides {
            hold_skip_detection: Some(false),
            hold_redetect_ticks: Some(OcrSettings::HOLD_REDETECT_TICKS_MAX),
            ..Default::default()
        }
        .validate()
        .unwrap();
        PackOcrOverrides {
            hold_redetect_ticks: Some(0),
            ..Default::default()
        }
        .validate()
        .expect_err("0 below 1");
    }

    #[test]
    fn serde_omits_none_field_and_roundtrips() {
        let original = PackOcrOverrides::default();
        let json = serde_json::to_string(&original).unwrap();
        assert_eq!(
            json, "{}",
            "empty override should serialize to empty object"
        );
        let back: PackOcrOverrides = serde_json::from_str(&json).unwrap();
        assert_eq!(back, original);
        assert!(back.is_empty());
    }

    #[test]
    fn validate_rejects_out_of_range_capture_interval() {
        let bad = PackOcrOverrides {
            capture_interval: Some(50),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
        let ok = PackOcrOverrides {
            capture_interval: Some(500),
            ..Default::default()
        };
        ok.validate().expect("valid override");
    }

    #[test]
    fn validate_uses_ocr_settings_bounds() {
        PackOcrOverrides {
            capture_interval: Some(OcrSettings::CAPTURE_INTERVAL_MIN),
            ..Default::default()
        }
        .validate()
        .unwrap();
        PackOcrOverrides {
            capture_interval: Some(OcrSettings::CAPTURE_INTERVAL_MAX),
            ..Default::default()
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn is_empty_when_all_fields_none_explicit() {
        assert!(PackOcrOverrides {
            capture_interval: None,
            adaptive_capture: None,
            backoff_after_quiet_ticks: None,
            backoff_max_interval_ms: None,
            hold_skip_detection: None,
            hold_redetect_ticks: None,
            match_strategy: None,
            confidence_threshold: None,
            min_text_length: None,
            emission_similarity: None,
            stable_frames: None,
        }
        .is_empty());
    }

    #[test]
    fn backoff_fields_validate_against_ocr_bounds() {
        PackOcrOverrides {
            backoff_after_quiet_ticks: Some(60),
            backoff_max_interval_ms: Some(800),
            ..Default::default()
        }
        .validate()
        .unwrap();
        PackOcrOverrides {
            backoff_after_quiet_ticks: Some(0),
            ..Default::default()
        }
        .validate()
        .expect_err("0 below 1");
        PackOcrOverrides {
            backoff_max_interval_ms: Some(50),
            ..Default::default()
        }
        .validate()
        .expect_err("50 below 100");
    }

    #[test]
    fn backoff_max_below_capture_interval_is_rejected() {
        PackOcrOverrides {
            capture_interval: Some(800),
            backoff_max_interval_ms: Some(500),
            ..Default::default()
        }
        .validate()
        .expect_err("backoff below capture_interval");
    }

    #[test]
    fn drop_redundant_clears_fields_matching_author_and_keeps_the_rest() {
        let author = PackOcrOverrides {
            capture_interval: Some(300),
            match_strategy: Some(MatchStrategy::WholeText),
            ..Default::default()
        };
        let mut user = PackOcrOverrides {
            capture_interval: Some(300), // matches author -> redundant
            match_strategy: Some(MatchStrategy::Typewriter), // differs -> kept
            adaptive_capture: Some(false), // author unset -> kept
            ..Default::default()
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.capture_interval, None);
        assert_eq!(user.match_strategy, Some(MatchStrategy::Typewriter));
        assert_eq!(user.adaptive_capture, Some(false));
    }

    #[test]
    fn drop_redundant_no_author_is_a_no_op() {
        let mut user = PackOcrOverrides {
            capture_interval: Some(300),
            ..Default::default()
        };
        user.drop_redundant(None);
        assert_eq!(user.capture_interval, Some(300));
    }

    #[test]
    fn serde_skips_none_backoff_fields() {
        let original = PackOcrOverrides {
            capture_interval: Some(250),
            backoff_after_quiet_ticks: Some(20),
            backoff_max_interval_ms: Some(750),
            match_strategy: Some(MatchStrategy::Typewriter),
            ..Default::default()
        };
        let json = serde_json::to_string(&original).unwrap();
        assert!(
            json.contains("\"backoff_after_quiet_ticks\":20"),
            "got: {json}"
        );
        assert!(
            json.contains("\"backoff_max_interval_ms\":750"),
            "got: {json}"
        );
        let back: PackOcrOverrides = serde_json::from_str(&json).unwrap();
        assert_eq!(back, original);
    }
}
