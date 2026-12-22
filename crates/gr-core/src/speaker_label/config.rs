use serde::{Deserialize, Serialize};
use specta::Type;

use super::label_template::LabelTemplate;
use crate::settings::SettingsError;
use crate::SubtitleSignal;

/// Most custom label patterns one ROI may carry.
pub const MAX_CUSTOM_PATTERNS: usize = 8;
/// Longest custom label pattern, in characters.
pub const MAX_CUSTOM_PATTERN_LEN: usize = 32;
/// Most colours across [`SpeakerLineColor::keep`] and [`SpeakerLineColor::drop`].
pub const MAX_LINE_COLORS: usize = 8;
/// Default share of a line's box that must match a colour for it to count.
pub const DEFAULT_LINE_COLOR_MIN_RATIO: f32 = 0.02;

fn default_min_ratio() -> f32 {
    DEFAULT_LINE_COLOR_MIN_RATIO
}

/// A built-in speaker-label shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SpeakerLabelPattern {
    /// `Name: text`, tolerating `;`, `|` and `!` for a misread colon — the
    /// legacy `strip_speaker_prefix` rule, unchanged.
    ColonPrefix,
    /// `[Name] text`, also `(Name)`, `<Name>`, `【Name】`, `「Name」`.
    BracketPrefix,
    /// A name on its own line above the dialogue (`EDWARD KENWAY`, `Diana`).
    NameLine,
}

/// Colour rule for lines drawn in a speaker-name colour.
///
/// Many games colour each character's name differently while the dialogue
/// keeps one colour, so naming the *dialogue* colour (`keep`) is the usual
/// setup; `drop` covers games where every label shares one colour. Evaluated
/// on the raw capture before recognition, so a dropped line costs no
/// recognizer pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SpeakerLineColor {
    /// Dialogue colours. When non-empty, a line whose box has too few pixels
    /// of any of them is a speaker label and is removed.
    #[serde(default)]
    pub keep: Vec<SubtitleSignal>,
    /// Label colours. A line whose box has enough of them, and more of them
    /// than of the dialogue colour, is removed.
    #[serde(default)]
    pub drop: Vec<SubtitleSignal>,
    /// Share of a line's box, in `(0, 1]`, that must match a colour for the
    /// line to count as drawn in it. Text ink rarely covers more than a fifth
    /// of its box, so small values are normal.
    #[serde(default = "default_min_ratio")]
    pub min_ratio: f32,
    /// Also cut a differently coloured name off the start of a line that is
    /// otherwise dialogue (`[Gorman] Długo…` with a cyan name), before
    /// recognition.
    #[serde(default)]
    pub trim_inline_labels: bool,
}

impl Default for SpeakerLineColor {
    fn default() -> Self {
        Self {
            keep: Vec::new(),
            drop: Vec::new(),
            min_ratio: DEFAULT_LINE_COLOR_MIN_RATIO,
            trim_inline_labels: false,
        }
    }
}

impl SpeakerLineColor {
    /// Whether any colour is configured; with none the rule is inert.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.keep.is_empty() || !self.drop.is_empty()
    }

    /// Validates the ratio and colour count.
    ///
    /// # Errors
    /// [`SettingsError::RoiSpeakerColorInvalid`] naming the offending field.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.min_ratio.is_finite() || self.min_ratio <= 0.0 || self.min_ratio > 1.0 {
            return Err(SettingsError::RoiSpeakerColorInvalid { field: "min_ratio" });
        }
        if self.keep.len() + self.drop.len() > MAX_LINE_COLORS {
            return Err(SettingsError::RoiSpeakerColorInvalid { field: "colors" });
        }
        let colors = self.keep.iter().chain(&self.drop);
        if colors.map(SubtitleSignal::validate).any(|r| r.is_err()) {
            return Err(SettingsError::RoiSpeakerColorInvalid { field: "colors" });
        }
        Ok(())
    }
}

/// Per-ROI speaker-label removal.
///
/// Replaces the boolean `RoiPreset::strip_speaker_prefix`. A preset without
/// this field keeps the boolean's meaning exactly (see
/// `RoiPreset::speaker_label_rules`), so every pack authored before it behaves
/// as it always did.
///
/// [`Default`] (what a newly drawn ROI starts with) removes nothing: every
/// built-in shape is opt-in, because each one can also eat real subtitle text
/// in a game that does not label speakers that way.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct SpeakerLabel {
    /// Built-in label shapes to remove.
    #[serde(default)]
    pub patterns: Vec<SpeakerLabelPattern>,
    /// Author patterns such as `[{name}]` — see [`LabelTemplate`].
    #[serde(default)]
    pub custom_patterns: Vec<String>,
    /// Optional colour rule. Serializes as `null` when unset.
    #[serde(default)]
    pub line_color: Option<SpeakerLineColor>,
}

impl SpeakerLabel {
    /// Whether `pattern` is enabled.
    #[must_use]
    pub fn has(&self, pattern: SpeakerLabelPattern) -> bool {
        self.patterns.contains(&pattern)
    }

    /// Validates every custom pattern and the colour rule.
    ///
    /// # Errors
    /// [`SettingsError::RoiSpeakerPatternInvalid`] for a bad pattern (or too
    /// many), [`SettingsError::RoiSpeakerColorInvalid`] for the colour rule.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.custom_patterns.len() > MAX_CUSTOM_PATTERNS {
            return Err(SettingsError::RoiSpeakerPatternInvalid {
                index: MAX_CUSTOM_PATTERNS,
                reason: format!("at most {MAX_CUSTOM_PATTERNS} custom patterns"),
            });
        }
        for (index, pattern) in self.custom_patterns.iter().enumerate() {
            if pattern.chars().count() > MAX_CUSTOM_PATTERN_LEN {
                return Err(SettingsError::RoiSpeakerPatternInvalid {
                    index,
                    reason: format!("at most {MAX_CUSTOM_PATTERN_LEN} characters"),
                });
            }
            LabelTemplate::parse(pattern).map_err(|e| SettingsError::RoiSpeakerPatternInvalid {
                index,
                reason: e.to_string(),
            })?;
        }
        if let Some(color) = &self.line_color {
            color.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_deserialize_to_an_inert_rule() {
        let label: SpeakerLabel = serde_json::from_str("{}").expect("parses");
        assert!(label.patterns.is_empty());
        assert!(label.custom_patterns.is_empty());
        assert!(label.line_color.is_none());
    }

    #[test]
    fn colour_rule_defaults_its_ratio() {
        let color: SpeakerLineColor =
            serde_json::from_str(r#"{"keep":[{"color":[0,0,0],"tolerance":60}]}"#).expect("parses");
        assert!((color.min_ratio - DEFAULT_LINE_COLOR_MIN_RATIO).abs() < f32::EPSILON);
        assert!(color.is_active());
        assert!(!color.trim_inline_labels);
    }

    #[test]
    fn rejects_bad_patterns_by_index() {
        let label = SpeakerLabel {
            custom_patterns: vec!["[{name}]".to_owned(), "[NAME]".to_owned()],
            ..SpeakerLabel::default()
        };
        assert!(matches!(
            label.validate(),
            Err(SettingsError::RoiSpeakerPatternInvalid { index: 1, .. })
        ));
    }

    #[test]
    fn rejects_out_of_range_ratio() {
        for min_ratio in [0.0, -0.1, 1.5, f32::NAN] {
            let label = SpeakerLabel {
                line_color: Some(SpeakerLineColor {
                    min_ratio,
                    ..SpeakerLineColor::default()
                }),
                ..SpeakerLabel::default()
            };
            assert!(label.validate().is_err(), "{min_ratio}");
        }
    }
}
