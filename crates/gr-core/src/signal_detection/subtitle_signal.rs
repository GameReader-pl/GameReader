use serde::{Deserialize, Serialize};
use specta::Type;

use super::{Hsv, HsvTolerance, OutlineRule, SignalDetectionError};

/// A single colour signal: pixels within a tolerance of `color`.
///
/// The colour model is, in order of precedence: [`Self::hsv`] when set, else
/// a per-channel box of [`Self::tolerance_rgb`], else the original box of
/// `tolerance` on every channel. Writers always keep `tolerance` as an RGB
/// approximation of the model in use, so an older app that only knows
/// `tolerance` applies a similar (never narrower) colour test.
///
/// The same type describes the speaker-label colour rule's `keep` / `drop`
/// colours; those use the colour model but ignore `max_ratio` and `outline`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SubtitleSignal {
    /// Target RGB triplet.
    pub color: [u8; 3],
    /// Per-channel distance tolerance in `[0, 255]`.
    pub tolerance: u8,
    /// Optional ceiling, as a share of the ROI in `(0, 1]`: when more of the
    /// ROI matches this signal, the frame is a scene (sky, snow, a white menu)
    /// rather than a subtitle and the signal mask rejects it. Per signal, so a
    /// background-box signal under [`super::SignalCombinator::All`] can cover
    /// most of the ROI while the text signal is capped. Read only by the
    /// signal mask; `None` (the default) means no ceiling.
    #[serde(default)]
    pub max_ratio: Option<f32>,
    /// Separate tolerances for R, G and B, replacing `tolerance` in the test.
    #[serde(default)]
    pub tolerance_rgb: Option<[u8; 3]>,
    /// Hue-based matching for saturated colours, replacing both RGB boxes.
    #[serde(default)]
    pub hsv: Option<HsvTolerance>,
    /// Count a pixel only when an outline lies next to it. Read only by the
    /// signal mask (not by the hold gate's per-pixel ink test).
    #[serde(default)]
    pub outline: Option<OutlineRule>,
}

impl SubtitleSignal {
    /// A signal with no ceiling.
    #[must_use]
    pub fn new(color: [u8; 3], tolerance: u8) -> Self {
        Self {
            color,
            tolerance,
            max_ratio: None,
            tolerance_rgb: None,
            hsv: None,
            outline: None,
        }
    }

    /// Returns `true` when `(r, g, b)` matches under the signal's colour
    /// model (HSV, per-channel RGB, or the original `tolerance` box).
    #[must_use]
    #[inline]
    pub fn matches(&self, r: u8, g: u8, b: u8) -> bool {
        if let Some(hsv) = &self.hsv {
            let [sr, sg, sb] = self.color;
            return hsv.matches(Hsv::from_rgb(sr, sg, sb), Hsv::from_rgb(r, g, b));
        }
        let [tr, tg, tb] = self.tolerance_rgb.unwrap_or([self.tolerance; 3]);
        let [sr, sg, sb] = self.color;
        r.abs_diff(sr) <= tr && g.abs_diff(sg) <= tg && b.abs_diff(sb) <= tb
    }

    /// The original test: every channel within `tolerance`. Used by the
    /// legacy gate, which runs only when no signal sets another model.
    #[must_use]
    #[inline]
    pub fn matches_cube(&self, r: u8, g: u8, b: u8) -> bool {
        let [sr, sg, sb] = self.color;
        let t = self.tolerance;
        r.abs_diff(sr) <= t && g.abs_diff(sg) <= t && b.abs_diff(sb) <= t
    }

    /// `true` when the signal uses anything beyond `{ color, tolerance }`.
    #[must_use]
    pub fn is_extended(&self) -> bool {
        self.max_ratio.is_some()
            || self.tolerance_rgb.is_some()
            || self.hsv.is_some()
            || self.outline.is_some()
    }

    /// Checks the optional parts: a ceiling in `(0, 1]`, a hue tolerance of
    /// at most half the wheel, an outline radius of `1..=3`, and at most one
    /// of `tolerance_rgb` / `hsv`.
    ///
    /// # Errors
    /// The first [`SignalDetectionError`] found.
    pub fn validate(&self) -> Result<(), SignalDetectionError> {
        if let Some(ratio) = self.max_ratio {
            if !ratio.is_finite() || ratio <= 0.0 || ratio > 1.0 {
                return Err(SignalDetectionError::MaxRatioOutOfRange { ratio });
            }
        }
        if self.hsv.is_some() && self.tolerance_rgb.is_some() {
            return Err(SignalDetectionError::TwoColorModels);
        }
        if let Some(hsv) = &self.hsv {
            hsv.validate()?;
        }
        if let Some(outline) = &self.outline {
            outline.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_box_is_inclusive_per_channel() {
        let signal = SubtitleSignal::new([100, 100, 100], 10);
        assert!(signal.matches(110, 90, 100));
        assert!(!signal.matches(111, 100, 100));
    }

    #[test]
    fn legacy_json_reads_without_a_ceiling() {
        let json = r#"{"color":[255,255,255],"tolerance":5}"#;
        let signal: SubtitleSignal = serde_json::from_str(json).unwrap();
        assert_eq!(signal, SubtitleSignal::new([255, 255, 255], 5));
        let written = serde_json::to_string(&signal).unwrap();
        assert_eq!(
            serde_json::from_str::<SubtitleSignal>(&written).unwrap(),
            signal
        );
    }

    #[test]
    fn per_channel_tolerance_replaces_the_cube() {
        let signal = SubtitleSignal {
            tolerance_rgb: Some([0, 20, 40]),
            ..SubtitleSignal::new([100, 100, 100], 5)
        };
        assert!(signal.matches(100, 120, 60));
        assert!(!signal.matches(101, 100, 100));
        assert!(signal.matches_cube(101, 100, 100));
        assert!(signal.is_extended());
    }

    #[test]
    fn hsv_takes_precedence_and_both_models_are_rejected() {
        let hsv = HsvTolerance {
            hue: 10,
            saturation: 60,
            value: 120,
        };
        let signal = SubtitleSignal {
            hsv: Some(hsv),
            ..SubtitleSignal::new([204, 73, 47], 0)
        };
        // A much darker red keeps its hue.
        assert!(signal.matches(110, 40, 25));
        assert!(!signal.matches(47, 73, 204));
        assert!(signal.validate().is_ok());
        let both = SubtitleSignal {
            tolerance_rgb: Some([1, 1, 1]),
            ..signal
        };
        assert_eq!(both.validate(), Err(SignalDetectionError::TwoColorModels));
    }

    #[test]
    fn max_ratio_must_be_a_positive_share() {
        for ratio in [0.0, -0.1, 1.5, f32::NAN] {
            let signal = SubtitleSignal {
                max_ratio: Some(ratio),
                ..SubtitleSignal::new([255, 255, 255], 5)
            };
            assert!(signal.validate().is_err(), "{ratio} must be rejected");
        }
        let signal = SubtitleSignal {
            max_ratio: Some(1.0),
            ..SubtitleSignal::new([255, 255, 255], 5)
        };
        assert!(signal.validate().is_ok());
    }
}
