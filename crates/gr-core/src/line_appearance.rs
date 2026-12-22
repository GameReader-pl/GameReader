use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::SettingsError;
use crate::SubtitleSignal;

/// Most colours one [`LineInkRule`] or [`LineBackgroundRule`] may carry.
pub const MAX_APPEARANCE_COLORS: usize = 8;
/// Default share of a line's ink that must match a text colour.
pub const DEFAULT_INK_MIN_RATIO: f32 = 0.3;

fn default_ink_min_ratio() -> f32 {
    DEFAULT_INK_MIN_RATIO
}

/// Per-line appearance check: a detected line is read only when it looks like
/// subtitle text.
///
/// Separates subtitles from other text inside the ROI that the whole-frame
/// signal mask and the centre-line bands cannot tell apart, such as a licence
/// plate on the car in front of the camera. Every condition is optional and
/// all enabled conditions must hold. Evaluated on the raw capture before
/// recognition, so a rejected line costs no recognizer pass.
///
/// All measurements are relative, so one profile holds across resolutions and
/// HDR/SDR captures: ink is measured against the line's own background, and
/// letter height as a share of the ROI height. Capture delivers 8-bit SDR on every
/// platform (Windows tone-maps HDR itself, Linux compositors do it before the
/// portal stream), so colours only need a tolerance for exposure shifts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct LineAppearance {
    /// Text colour condition. Serializes as `null` when unset.
    #[serde(default)]
    pub ink: Option<LineInkRule>,
    /// Background colour condition, for subtitles drawn on a box.
    #[serde(default)]
    pub background: Option<LineBackgroundRule>,
    /// Text height condition.
    #[serde(default)]
    pub height: Option<LineHeightRange>,
}

/// Keeps a line only when enough of its ink is drawn in a subtitle colour.
///
/// Ink is every pixel of the line's box that differs clearly from the box's
/// background, so the test works with and without a subtitle box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct LineInkRule {
    /// Subtitle text colours. Empty makes the condition inert.
    #[serde(default)]
    pub colors: Vec<SubtitleSignal>,
    /// Share of the line's ink, in `(0, 1]`, that must match one of
    /// [`Self::colors`]. Outlines and anti-aliasing are ink too, so values
    /// well below one are normal.
    #[serde(default = "default_ink_min_ratio")]
    pub min_ratio: f32,
}

impl Default for LineInkRule {
    fn default() -> Self {
        Self {
            colors: Vec::new(),
            min_ratio: DEFAULT_INK_MIN_RATIO,
        }
    }
}

/// Keeps a line only when its background matches a subtitle box colour.
///
/// A line passes when at least half of its box's non-ink pixels (the space
/// between the glyphs) match one of the colours, so padding that reaches past a
/// tight subtitle box onto the scene does not fail it, while text drawn
/// straight on the scene does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct LineBackgroundRule {
    /// Subtitle box colours. Empty makes the condition inert.
    #[serde(default)]
    pub colors: Vec<SubtitleSignal>,
}

/// Keeps a line only when its letter height, as a share of the ROI height,
/// lies in `[min_ratio, max_ratio]`.
///
/// The letter height is measured on the line's ink (the dense band of rows
/// the glyph bodies fill), not on the detector box: the box's padding grows
/// with the line's length, a slight tilt of a long line inflates it, and the
/// ROI edge clamps it, so identical letters gave different box heights. A
/// line without measurable ink falls back to its box height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
pub struct LineHeightRange {
    /// Lowest accepted share of the ROI height, in `[0, 1]`.
    pub min_ratio: f32,
    /// Highest accepted share of the ROI height, in `[min_ratio, 1]`.
    pub max_ratio: f32,
}

impl LineAppearance {
    /// The text colour condition, when it has a colour.
    #[must_use]
    pub fn active_ink(&self) -> Option<&LineInkRule> {
        self.ink.as_ref().filter(|rule| !rule.colors.is_empty())
    }

    /// The background condition, when it has a colour.
    #[must_use]
    pub fn active_background(&self) -> Option<&LineBackgroundRule> {
        self.background
            .as_ref()
            .filter(|rule| !rule.colors.is_empty())
    }

    /// Whether any condition can reject a line; with none the check is inert.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active_ink().is_some() || self.active_background().is_some() || self.height.is_some()
    }

    /// Validates ratios, the height range and colour counts.
    ///
    /// # Errors
    /// [`SettingsError::RoiLineAppearanceInvalid`] naming the offending field.
    pub fn validate(&self) -> Result<(), SettingsError> {
        let invalid = |field| Err(SettingsError::RoiLineAppearanceInvalid { field });
        if let Some(ink) = &self.ink {
            if !ink.min_ratio.is_finite() || ink.min_ratio <= 0.0 || ink.min_ratio > 1.0 {
                return invalid("ink.min_ratio");
            }
            if !colors_valid(&ink.colors) {
                return invalid("ink.colors");
            }
        }
        if let Some(background) = &self.background {
            if !colors_valid(&background.colors) {
                return invalid("background.colors");
            }
        }
        if let Some(height) = self.height {
            let in_unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
            if !in_unit(height.min_ratio)
                || !in_unit(height.max_ratio)
                || height.min_ratio > height.max_ratio
            {
                return invalid("height");
            }
        }
        Ok(())
    }
}

fn colors_valid(colors: &[SubtitleSignal]) -> bool {
    colors.len() <= MAX_APPEARANCE_COLORS && colors.iter().all(|c| c.validate().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white() -> SubtitleSignal {
        SubtitleSignal {
            color: [255, 255, 255],
            tolerance: 48,
            max_ratio: None,
            tolerance_rgb: None,
            hsv: None,
            outline: None,
        }
    }

    #[test]
    fn empty_profile_is_inert() {
        assert!(!LineAppearance::default().is_active());
        let empty_lists = LineAppearance {
            ink: Some(LineInkRule::default()),
            background: Some(LineBackgroundRule::default()),
            height: None,
        };
        assert!(
            !empty_lists.is_active(),
            "colourless conditions reject nothing"
        );
    }

    #[test]
    fn any_condition_activates() {
        let ink = LineAppearance {
            ink: Some(LineInkRule {
                colors: vec![white()],
                ..LineInkRule::default()
            }),
            ..LineAppearance::default()
        };
        assert!(ink.is_active());
        let height = LineAppearance {
            height: Some(LineHeightRange {
                min_ratio: 0.1,
                max_ratio: 0.3,
            }),
            ..LineAppearance::default()
        };
        assert!(height.is_active());
    }

    #[test]
    fn missing_fields_deserialize_to_defaults() {
        let parsed: LineAppearance =
            serde_json::from_str(r#"{"ink":{"colors":[]}}"#).expect("valid json");
        assert_eq!(parsed.ink.map(|r| r.min_ratio), Some(DEFAULT_INK_MIN_RATIO));
        assert_eq!(parsed.background, None);
        assert_eq!(parsed.height, None);
    }

    #[test]
    fn rejects_bad_ratio_range_and_colour_count() {
        let bad_ratio = LineAppearance {
            ink: Some(LineInkRule {
                colors: vec![white()],
                min_ratio: 0.0,
            }),
            ..LineAppearance::default()
        };
        assert_eq!(
            bad_ratio.validate(),
            Err(SettingsError::RoiLineAppearanceInvalid {
                field: "ink.min_ratio"
            })
        );
        let inverted = LineAppearance {
            height: Some(LineHeightRange {
                min_ratio: 0.5,
                max_ratio: 0.2,
            }),
            ..LineAppearance::default()
        };
        assert_eq!(
            inverted.validate(),
            Err(SettingsError::RoiLineAppearanceInvalid { field: "height" })
        );
        let too_many = LineAppearance {
            background: Some(LineBackgroundRule {
                colors: vec![white(); MAX_APPEARANCE_COLORS + 1],
            }),
            ..LineAppearance::default()
        };
        assert_eq!(
            too_many.validate(),
            Err(SettingsError::RoiLineAppearanceInvalid {
                field: "background.colors"
            })
        );
    }
}
