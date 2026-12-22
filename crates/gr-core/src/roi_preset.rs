use serde::{Deserialize, Serialize};
use specta::Type;

use crate::center_line_filter::CenterLineFilter;
use crate::line_appearance::LineAppearance;
use crate::multi_line_tracking::MultiLineTracking;
use crate::preprocessing_step::{PreprocessingStep, PreprocessingStepError};
use crate::settings::SettingsError;
use crate::signal_detection::{SignalDetectionError, SubtitleDetectionConfig};
use crate::speaker_label::{SpeakerLabel, SpeakerLabelRules, SpeakerLineColor};
use crate::{RoiGeometry, RoiRect, RoiSpec};

const MAX_ROI_NAME_LEN: usize = 128;

/// A single OCR ROI configuration embedded in a voice pack: the capture
/// regions a pack author drew. Read from the pack's `preset.json` at
/// install and stored on the pack row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct RoiPreset {
    /// Human-readable name for the ROI (e.g. "subtitle-bottom"). Must be
    /// non-empty after trimming and ≤ 128 chars.
    pub name: String,
    /// Normalized authoring-frame rectangle.
    pub rect: RoiRect,
    /// Projection strategy. Defaults to [`RoiGeometry::Stretch`] when
    /// missing in JSON.
    #[serde(default)]
    pub geometry: RoiGeometry,
    /// Preprocessing steps applied in order to the captured crop before OCR.
    #[serde(default)]
    pub preprocessing: Vec<PreprocessingStep>,
    /// Optional color-signal gate that suppresses OCR frames without
    /// sufficient matching pixels.
    #[serde(default)]
    pub signal_detection: Option<SubtitleDetectionConfig>,
    /// Optional spatial gate: a recognised line is kept only if it
    /// horizontally overlaps one of these vertical bands. Separates
    /// subtitles from HUD text sharing the same ROI. Serializes as `null`
    /// when unset, matching `signal_detection`.
    #[serde(default)]
    pub center_line_filter: Option<CenterLineFilter>,
    /// Optional per-line appearance check (text colour, background colour,
    /// text height) that drops detected lines which do not look like
    /// subtitles, such as a licence plate inside the ROI. Omitted from JSON
    /// when unset so presets without it stay byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_appearance: Option<LineAppearance>,
    /// Legacy speaker-label switch: when `true` and [`Self::speaker_label`]
    /// is unset, a leading `Name:` / `Name;` / `Name|` / `Name!` prefix is
    /// stripped before matching. Ignored once `speaker_label` is set; writers
    /// keep it equal to "the colon pattern is on" so an older app reading a
    /// newer preset still strips the common form.
    #[serde(default)]
    pub strip_speaker_prefix: bool,
    /// Speaker-label removal (patterns, custom patterns, colour rule).
    /// `None` — every preset written before this field — falls back to
    /// [`Self::strip_speaker_prefix`]. Serializes as `null` when unset.
    #[serde(default)]
    pub speaker_label: Option<SpeakerLabel>,
    /// Optional opt-in to tracking each visual line of this ROI separately, so
    /// simultaneous lines from different speakers each play once. `None`
    /// (the default) keeps the historical behaviour: every kept line is joined
    /// into a single subtitle. Serializes as `null` when unset, matching
    /// `signal_detection` / `center_line_filter`.
    #[serde(default)]
    pub multi_line: Option<MultiLineTracking>,
}

impl RoiPreset {
    /// Combines `rect` + `geometry` into a [`RoiSpec`] ready for
    /// `to_pixels(target_w, target_h)`.
    #[must_use]
    pub fn spec(&self) -> RoiSpec {
        RoiSpec {
            rect: self.rect.clone(),
            geometry: self.geometry,
        }
    }

    /// The speaker-label text rules in force for this ROI, or `None` when no
    /// rule is enabled.
    ///
    /// A preset without [`Self::speaker_label`] maps its legacy boolean to
    /// exactly the `Name:` rule it always ran.
    #[must_use]
    pub fn speaker_label_rules(&self) -> Option<SpeakerLabelRules<'_>> {
        let rules = match &self.speaker_label {
            Some(label) => SpeakerLabelRules::from_label(label),
            None if self.strip_speaker_prefix => SpeakerLabelRules::legacy_colon(),
            None => return None,
        };
        (!rules.is_empty()).then_some(rules)
    }

    /// The speaker-label colour rule, when one with at least one colour is
    /// configured.
    #[must_use]
    pub fn speaker_line_color(&self) -> Option<&SpeakerLineColor> {
        self.speaker_label
            .as_ref()
            .and_then(|label| label.line_color.as_ref())
            .filter(|color| color.is_active())
    }

    /// The line-appearance check, when at least one condition can reject a
    /// line.
    #[must_use]
    pub fn active_line_appearance(&self) -> Option<&LineAppearance> {
        self.line_appearance
            .as_ref()
            .filter(|appearance| appearance.is_active())
    }

    /// Whether a pre-recognition rule needs the raw capture colours.
    #[must_use]
    pub fn needs_raw_colors(&self) -> bool {
        self.speaker_line_color().is_some() || self.active_line_appearance().is_some()
    }

    /// Validates name length, normalized-coord range, anchored reference
    /// frame, and every preprocessing step. Returns the first violation as
    /// a [`SettingsError`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(SettingsError::RoiNameEmpty);
        }
        if name.len() > MAX_ROI_NAME_LEN {
            return Err(SettingsError::RoiNameTooLong {
                max: MAX_ROI_NAME_LEN,
            });
        }
        let x_end = self.rect.x + self.rect.width;
        let y_end = self.rect.y + self.rect.height;
        let in_range = (0.0..=1.0).contains(&self.rect.x)
            && (0.0..=1.0).contains(&self.rect.y)
            && x_end >= 0.0
            && y_end >= 0.0
            && x_end <= 1.0
            && y_end <= 1.0;
        if !in_range {
            return Err(SettingsError::RoiRectOutOfRange);
        }
        if let RoiGeometry::Anchored { reference, .. } = self.geometry {
            if reference.width == 0 || reference.height == 0 {
                return Err(SettingsError::RoiReferenceFrameInvalid {
                    width: reference.width,
                    height: reference.height,
                });
            }
        }
        for step in &self.preprocessing {
            step.validate().map_err(map_preprocessing_error)?;
        }
        if let Some(cfg) = &self.signal_detection {
            cfg.validate().map_err(map_signal_error)?;
        }
        if let Some(filter) = &self.center_line_filter {
            filter.validate()?;
        }
        if let Some(multi_line) = &self.multi_line {
            multi_line.validate()?;
        }
        if let Some(label) = &self.speaker_label {
            label.validate()?;
        }
        if let Some(appearance) = &self.line_appearance {
            appearance.validate()?;
        }
        let rotates = self
            .preprocessing
            .iter()
            .any(|step| matches!(step, PreprocessingStep::Rotate { .. }));
        if rotates && self.speaker_line_color().is_some() {
            return Err(SettingsError::RoiSpeakerColorWithRotation);
        }
        if rotates && self.active_line_appearance().is_some() {
            return Err(SettingsError::RoiLineAppearanceWithRotation);
        }
        Ok(())
    }
}

fn map_preprocessing_error(e: PreprocessingStepError) -> SettingsError {
    SettingsError::InvalidPreprocessingStep(e.to_string())
}

fn map_signal_error(e: SignalDetectionError) -> SettingsError {
    SettingsError::Constraint(format!("signal detection: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roi() -> RoiPreset {
        RoiPreset {
            name: "subtitle-bottom".to_owned(),
            rect: RoiRect {
                x: 0.0,
                y: 0.7,
                width: 1.0,
                height: 0.3,
            },
            geometry: RoiGeometry::default(),
            preprocessing: vec![PreprocessingStep::Grayscale],
            signal_detection: None,
            center_line_filter: None,
            line_appearance: None,
            strip_speaker_prefix: false,
            speaker_label: None,
            multi_line: None,
        }
    }

    #[test]
    fn valid_preset_passes() {
        assert!(roi().validate().is_ok());
    }

    #[test]
    fn empty_name_fails() {
        let mut r = roi();
        r.name = "".to_owned();
        assert!(r.validate().is_err());
    }

    #[test]
    fn whitespace_name_fails() {
        let mut r = roi();
        r.name = "   ".to_owned();
        assert!(r.validate().is_err());
    }

    #[test]
    fn name_too_long_fails() {
        let mut r = roi();
        r.name = "a".repeat(MAX_ROI_NAME_LEN + 1);
        assert!(r.validate().is_err());
    }

    #[test]
    fn out_of_range_rect_fails() {
        let mut r = roi();
        // Negative x is out of the [0,1] range the contract requires.
        r.rect = RoiRect {
            x: -0.1,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        };
        assert!(r.validate().is_err());
    }

    #[test]
    fn missing_geometry_deserializes_as_stretch() {
        let json = r#"{
            "name":"subtitle-bottom",
            "rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}
        }"#;
        let roi: RoiPreset = serde_json::from_str(json).unwrap();
        assert_eq!(roi.geometry, RoiGeometry::Stretch);
    }

    #[test]
    fn missing_center_line_filter_deserializes_as_none() {
        let json = r#"{
            "name":"subtitle-bottom",
            "rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}
        }"#;
        let roi: RoiPreset = serde_json::from_str(json).unwrap();
        assert!(roi.center_line_filter.is_none());
        assert!(roi.validate().is_ok());
    }

    #[test]
    fn missing_multi_line_deserializes_as_none() {
        // Every preset.json written before this feature must keep parsing —
        // and keep the joined behaviour it was authored against.
        let json = r#"{
            "name":"subtitle-bottom",
            "rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}
        }"#;
        let roi: RoiPreset = serde_json::from_str(json).unwrap();
        assert!(roi.multi_line.is_none());
        assert!(roi.validate().is_ok());
    }

    #[test]
    fn valid_multi_line_passes_roi_validation() {
        let mut r = roi();
        r.multi_line = Some(crate::MultiLineTracking::default());
        assert!(r.validate().is_ok());
    }

    #[test]
    fn invalid_multi_line_fails_roi_validation() {
        let mut r = roi();
        r.multi_line = Some(crate::MultiLineTracking {
            coalesce_frames: 0,
            forget_frames: 0,
        });
        assert!(matches!(
            r.validate(),
            Err(SettingsError::RoiMultiLineInvalid {
                field: "forget_frames"
            })
        ));
    }

    #[test]
    fn legacy_presets_keep_their_speaker_strip() {
        // Written before `speaker_label` existed: the boolean alone decides.
        let on: RoiPreset = serde_json::from_str(
            r#"{"name":"s","rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3},
                "strip_speaker_prefix":true}"#,
        )
        .unwrap();
        assert!(on.speaker_label.is_none());
        let rules = on.speaker_label_rules().expect("legacy strip stays on");
        assert_eq!(rules, SpeakerLabelRules::legacy_colon());
        assert_eq!(rules.strip_prefix("Eredin: Hej"), Some("Hej"));
        assert_eq!(rules.strip_prefix("[Gorman] Hej"), None);

        let off: RoiPreset = serde_json::from_str(
            r#"{"name":"s","rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}}"#,
        )
        .unwrap();
        assert!(off.speaker_label_rules().is_none());
        assert!(off.speaker_line_color().is_none());
    }

    #[test]
    fn speaker_label_overrides_the_legacy_boolean() {
        let mut r = roi();
        r.strip_speaker_prefix = true;
        r.speaker_label = Some(SpeakerLabel {
            patterns: vec![crate::SpeakerLabelPattern::BracketPrefix],
            custom_patterns: Vec::new(),
            line_color: None,
        });
        let rules = r.speaker_label_rules().expect("bracket rule");
        assert_eq!(rules.strip_prefix("Eredin: Hej"), None);
        assert_eq!(rules.strip_prefix("[Gorman] Hej"), Some("Hej"));
    }

    #[test]
    fn colour_rule_rejects_rotation() {
        let mut r = roi();
        r.speaker_label = Some(SpeakerLabel {
            line_color: Some(SpeakerLineColor {
                keep: vec![crate::SubtitleSignal::new([255, 255, 255], 40)],
                ..SpeakerLineColor::default()
            }),
            ..SpeakerLabel::default()
        });
        assert!(r.validate().is_ok());
        r.preprocessing
            .push(PreprocessingStep::Rotate { degrees: 2.0 });
        assert!(matches!(
            r.validate(),
            Err(SettingsError::RoiSpeakerColorWithRotation)
        ));
    }

    #[test]
    fn line_appearance_rejects_rotation_and_is_omitted_when_unset() {
        let mut r = roi();
        let json = serde_json::to_string(&r).expect("serializes");
        assert!(
            !json.contains("line_appearance"),
            "presets without the check stay byte-identical"
        );
        r.line_appearance = Some(crate::LineAppearance {
            height: Some(crate::LineHeightRange {
                min_ratio: 0.05,
                max_ratio: 0.2,
            }),
            ..crate::LineAppearance::default()
        });
        assert!(r.validate().is_ok());
        assert!(r.needs_raw_colors());
        r.preprocessing
            .push(PreprocessingStep::Rotate { degrees: 2.0 });
        assert!(matches!(
            r.validate(),
            Err(SettingsError::RoiLineAppearanceWithRotation)
        ));
        // An inert profile reads nothing, so it cannot conflict with rotation.
        r.line_appearance = Some(crate::LineAppearance::default());
        assert!(r.validate().is_ok());
        assert!(!r.needs_raw_colors());
    }

    #[test]
    fn invalid_center_line_filter_fails_validation() {
        let mut r = roi();
        r.center_line_filter = Some(crate::CenterLineFilter {
            bands: vec![crate::CenterLineBand {
                start_ratio: 0.9,
                width_ratio: 0.5,
                enabled: true,
            }],
        });
        assert!(matches!(
            r.validate(),
            Err(SettingsError::RoiCenterLineBandInvalid { index: 0 })
        ));
    }

    #[test]
    fn valid_center_line_filter_passes_validation() {
        let mut r = roi();
        r.center_line_filter = Some(crate::CenterLineFilter {
            bands: vec![crate::CenterLineBand::centered(0.5)],
        });
        assert!(r.validate().is_ok());
    }

    #[test]
    fn zero_reference_frame_fails_validation() {
        let mut r = roi();
        r.geometry = RoiGeometry::Anchored {
            reference: crate::ReferenceFrame {
                width: 0,
                height: 1080,
            },
            anchor: None,
            ui_scale: None,
        };
        assert!(matches!(
            r.validate(),
            Err(SettingsError::RoiReferenceFrameInvalid {
                width: 0,
                height: 1080
            })
        ));
    }
}
