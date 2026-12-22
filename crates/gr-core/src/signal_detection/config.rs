use serde::{Deserialize, Serialize};
use specta::Type;

use super::mask_variant::validate_variants;
use super::{MaskVariant, SignalDetectionError, SubtitleSignal};

/// How multiple [`SubtitleSignal`]s combine into the gate decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum SignalCombinator {
    /// The gate passes when the union of pixels matching *any* signal
    /// reaches the floor.
    Any,
    /// The gate passes only when *every* signal independently reaches the
    /// floor somewhere in the frame (e.g. a dark-background signal and a
    /// light-subtitle-text signal both need their own pixel presence — they
    /// don't need to be the same pixel).
    All,
}

/// A ROI can declare a "signal" — a colour-range gate that suppresses the
/// frame from being OCR'd unless enough pixels match the configured subtitle
/// colours. With `signals` empty the gate is effectively disabled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SubtitleDetectionConfig {
    /// Color signals contributing to the gate.
    #[serde(default)]
    pub signals: Vec<SubtitleSignal>,
    /// How the signals combine (Any / All).
    pub combinator: SignalCombinator,
    /// Minimum number of matching pixels required to let the frame through.
    /// Ignored when [`Self::min_ratio`] is set, but writers keep it equal to
    /// that share of the ROI on the author's reference frame, so an app that
    /// predates `min_ratio` still applies a sensible floor.
    pub min_signal_pixels: u32,
    /// Floor as a share of the ROI in `[0, 1]`. Unlike the pixel count it
    /// holds at any capture resolution. `None` keeps the pixel floor.
    #[serde(default)]
    pub min_ratio: Option<f32>,
    /// Colours that never count: a pixel matching any of these is ignored by
    /// every signal (and by the hold gate's subtitle fingerprint), e.g. a
    /// pale-grey sky that a white text signal would otherwise pick up.
    #[serde(default)]
    pub exclude: Vec<SubtitleSignal>,
    /// Alternative subtitle styles; when not empty they replace `combinator`
    /// and the floor: the gate passes when any [`MaskVariant`] holds, i.e.
    /// every term of it (a set of signals with its own floor and optional
    /// ceiling) holds. Exclusions and per-signal `max_ratio` still apply.
    /// One ROI can then accept "dark box AND white text" or "dark box AND
    /// orange text" with the box and the text measured against different
    /// shares. Writers keep `combinator = Any` and the floor at the smallest
    /// term floor, so an app that predates variants gates on the plain
    /// union, which every variant implies: it only lets more frames through.
    #[serde(default)]
    pub variants: Vec<MaskVariant>,
}

impl Default for SubtitleDetectionConfig {
    fn default() -> Self {
        Self {
            signals: Vec::new(),
            combinator: SignalCombinator::Any,
            min_signal_pixels: 0,
            min_ratio: None,
            exclude: Vec::new(),
            variants: Vec::new(),
        }
    }
}

impl SubtitleDetectionConfig {
    /// The floor in pixels for a ROI of `total_pixels`: `min_ratio` of it
    /// (rounded up) when set, else `min_signal_pixels`.
    #[must_use]
    pub fn floor_pixels(&self, total_pixels: u32) -> u32 {
        match self.min_ratio {
            Some(ratio) => ratio_of(ratio, total_pixels, Rounding::Up),
            None => self.min_signal_pixels,
        }
    }

    /// The ceiling in pixels of `signal` for a ROI of `total_pixels`, or
    /// `None` when it has no `max_ratio`. Rounded down: a frame passes while
    /// the signal covers at most this many pixels.
    #[must_use]
    pub fn ceiling_pixels(signal: &SubtitleSignal, total_pixels: u32) -> Option<u32> {
        signal
            .max_ratio
            .map(|ratio| ratio_of(ratio, total_pixels, Rounding::Down))
    }

    /// `true` when the configuration uses nothing beyond the original
    /// `{ signals, combinator, min_signal_pixels }` gate with `{ color,
    /// tolerance }` signals, so the evaluator can keep its original fast path
    /// (which tests colours with [`SubtitleSignal::matches_cube`]).
    #[must_use]
    pub fn is_legacy(&self) -> bool {
        self.min_ratio.is_none()
            && self.exclude.is_empty()
            && self.variants.is_empty()
            && self.signals.iter().all(|s| !s.is_extended())
    }

    /// `true` when `(r, g, b)` matches one of the [`Self::exclude`] colours.
    #[must_use]
    #[inline]
    pub fn is_excluded(&self, r: u8, g: u8, b: u8) -> bool {
        self.exclude.iter().any(|s| s.matches(r, g, b))
    }

    /// Checks the optional shares. The original fields are bounded by their
    /// types and cannot be invalid.
    pub fn validate(&self) -> Result<(), SignalDetectionError> {
        if let Some(ratio) = self.min_ratio {
            if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
                return Err(SignalDetectionError::MinRatioOutOfRange { ratio });
            }
        }
        for signal in self.signals.iter().chain(&self.exclude) {
            signal.validate()?;
        }
        validate_variants(&self.variants, self.signals.len())?;
        if let (SignalCombinator::All, Some(floor)) = (self.combinator, self.min_ratio) {
            let capped_below = self
                .signals
                .iter()
                .position(|s| s.max_ratio.is_some_and(|ceiling| ceiling < floor));
            if let Some(signal) = capped_below {
                return Err(SignalDetectionError::CeilingBelowFloor { signal });
            }
        }
        Ok(())
    }
}

pub(super) enum Rounding {
    Up,
    Down,
}

pub(super) fn ratio_of(ratio: f32, total_pixels: u32, rounding: Rounding) -> u32 {
    let exact = f64::from(ratio.clamp(0.0, 1.0)) * f64::from(total_pixels);
    let rounded = match rounding {
        Rounding::Up => exact.ceil(),
        Rounding::Down => exact.floor(),
    };
    // `ratio` is clamped to [0, 1], so the product never exceeds `total_pixels`.
    rounded as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white() -> SubtitleSignal {
        SubtitleSignal::new([255, 255, 255], 10)
    }

    #[test]
    fn default_disables_the_gate() {
        let cfg = SubtitleDetectionConfig::default();
        assert!(cfg.signals.is_empty());
        assert_eq!(cfg.min_signal_pixels, 0);
        assert!(cfg.is_legacy());
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn legacy_json_reads_as_legacy_and_round_trips() {
        let json = r#"{"signals":[{"color":[204,73,47],"tolerance":10}],"combinator":"all","min_signal_pixels":20}"#;
        let cfg: SubtitleDetectionConfig = serde_json::from_str(json).unwrap();
        assert!(cfg.is_legacy());
        let written = serde_json::to_string(&cfg).unwrap();
        let back: SubtitleDetectionConfig = serde_json::from_str(&written).unwrap();
        assert_eq!(back, cfg);
        assert!(back.is_legacy());
    }

    /// The shape an app that predates `min_ratio`, `exclude` and `max_ratio`
    /// deserializes. No preset type denies unknown fields, so new output must
    /// load there with the legacy fields intact.
    #[derive(Deserialize)]
    struct OldConfig {
        signals: Vec<OldSignal>,
        combinator: SignalCombinator,
        min_signal_pixels: u32,
    }

    #[derive(Deserialize)]
    struct OldSignal {
        color: [u8; 3],
        tolerance: u8,
    }

    #[test]
    fn an_older_app_reads_new_output_with_its_legacy_fields() {
        let cfg = SubtitleDetectionConfig {
            signals: vec![SubtitleSignal {
                max_ratio: Some(0.25),
                ..white()
            }],
            combinator: SignalCombinator::All,
            min_signal_pixels: 120,
            min_ratio: Some(0.01),
            exclude: vec![SubtitleSignal::new([128, 128, 128], 4)],
            variants: vec![MaskVariant {
                terms: vec![super::super::MaskTerm {
                    signals: vec![0],
                    min_ratio: 0.01,
                    max_ratio: None,
                }],
            }],
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let old: OldConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(old.min_signal_pixels, 120);
        assert_eq!(old.combinator, SignalCombinator::All);
        assert_eq!(old.signals.len(), 1);
        assert_eq!(old.signals[0].color, [255, 255, 255]);
        assert_eq!(old.signals[0].tolerance, 10);
    }

    #[test]
    fn variants_are_optional_and_leave_the_legacy_path() {
        let legacy: SubtitleDetectionConfig = serde_json::from_str(
            r#"{"signals":[{"color":[255,255,255],"tolerance":5}],"combinator":"any","min_signal_pixels":10}"#,
        )
        .unwrap();
        assert!(legacy.variants.is_empty());
        assert!(legacy.is_legacy());
        let cfg = SubtitleDetectionConfig {
            signals: vec![white()],
            variants: vec![MaskVariant {
                terms: vec![super::super::MaskTerm {
                    signals: vec![0],
                    min_ratio: 0.01,
                    max_ratio: None,
                }],
            }],
            ..SubtitleDetectionConfig::default()
        };
        assert!(!cfg.is_legacy());
        assert!(cfg.validate().is_ok());
        let bad = SubtitleDetectionConfig {
            signals: Vec::new(),
            ..cfg
        };
        assert!(matches!(
            bad.validate(),
            Err(SignalDetectionError::TermInvalid {
                variant: 0,
                term: 0,
                ..
            })
        ));
    }

    #[test]
    fn floor_uses_the_ratio_when_set_and_rounds_up() {
        let mut cfg = SubtitleDetectionConfig {
            signals: vec![white()],
            min_signal_pixels: 50,
            ..SubtitleDetectionConfig::default()
        };
        assert_eq!(cfg.floor_pixels(10_000), 50);
        cfg.min_ratio = Some(0.0025);
        assert_eq!(cfg.floor_pixels(10_000), 25);
        assert_eq!(cfg.floor_pixels(1_001), 3);
        assert!(!cfg.is_legacy());
    }

    #[test]
    fn ceiling_rounds_down_and_is_per_signal() {
        let capped = SubtitleSignal {
            max_ratio: Some(0.3),
            ..white()
        };
        assert_eq!(
            SubtitleDetectionConfig::ceiling_pixels(&capped, 1_001),
            Some(300)
        );
        assert_eq!(
            SubtitleDetectionConfig::ceiling_pixels(&white(), 1_001),
            None
        );
    }

    #[test]
    fn exclusion_marks_matching_pixels() {
        let cfg = SubtitleDetectionConfig {
            exclude: vec![SubtitleSignal::new([200, 200, 210], 8)],
            ..SubtitleDetectionConfig::default()
        };
        assert!(cfg.is_excluded(205, 195, 215));
        assert!(!cfg.is_excluded(255, 255, 255));
        assert!(!cfg.is_legacy());
    }

    #[test]
    fn validation_rejects_out_of_range_shares() {
        let cfg = SubtitleDetectionConfig {
            min_ratio: Some(1.5),
            ..SubtitleDetectionConfig::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(SignalDetectionError::MinRatioOutOfRange { ratio: 1.5 })
        );
        let cfg = SubtitleDetectionConfig {
            exclude: vec![SubtitleSignal {
                max_ratio: Some(0.0),
                ..white()
            }],
            ..SubtitleDetectionConfig::default()
        };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn all_with_a_ceiling_below_the_floor_is_rejected() {
        let text = SubtitleSignal {
            max_ratio: Some(0.01),
            ..white()
        };
        let mut cfg = SubtitleDetectionConfig {
            signals: vec![SubtitleSignal::new([0, 0, 0], 10), text],
            combinator: SignalCombinator::All,
            min_ratio: Some(0.02),
            ..SubtitleDetectionConfig::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(SignalDetectionError::CeilingBelowFloor { signal: 1 })
        );
        // Under `Any` the union can still clear the floor.
        cfg.combinator = SignalCombinator::Any;
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn new_fields_round_trip() {
        let cfg = SubtitleDetectionConfig {
            signals: vec![SubtitleSignal {
                max_ratio: Some(0.25),
                ..white()
            }],
            min_ratio: Some(0.01),
            exclude: vec![SubtitleSignal::new([128, 128, 128], 4)],
            ..SubtitleDetectionConfig::default()
        };
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["min_ratio"], serde_json::json!(0.01_f32));
        assert_eq!(json["signals"][0]["max_ratio"], serde_json::json!(0.25_f32));
        assert_eq!(json["exclude"][0]["tolerance"], 4);
        // The legacy floor is always present for older readers.
        assert!(json.get("min_signal_pixels").is_some());
        let back: SubtitleDetectionConfig = serde_json::from_value(json).unwrap();
        assert_eq!(back, cfg);
    }
}
