use serde::{Deserialize, Serialize};
use specta::Type;

use crate::roi_preset::RoiPreset;
use crate::settings::error::SettingsError;
use crate::RoiGeometry;

use super::error::roi_name_max_len;

/// OCR ROI configuration embedded in a voice pack: the capture regions a
/// pack author drew. Read from the pack's `preset.json` at install and
/// stored on the pack row. Pack-authored runtime overrides (sound/OCR/HOOK)
/// no longer live here — they live on `VoicePackSettings` (`settings.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Preset {
    /// Capture regions the pack author drew, in declaration order.
    pub rois: Vec<RoiPreset>,
}

impl Preset {
    /// Validates every ROI's name, normalized rect, anchored reference, and
    /// preprocessing steps. Returns the first violation as a [`SettingsError`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        for roi in &self.rois {
            if roi.name.trim().is_empty() {
                return Err(SettingsError::RoiNameEmpty);
            }
            if roi.name.len() > roi_name_max_len() {
                return Err(SettingsError::RoiNameTooLong {
                    max: roi_name_max_len(),
                });
            }
            roi.validate()?;
        }
        Ok(())
    }
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            rois: vec![RoiPreset {
                name: "full-screen".to_owned(),
                rect: crate::RoiRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                },
                geometry: RoiGeometry::default(),
                preprocessing: vec![],
                signal_detection: None,
                center_line_filter: None,
                line_appearance: None,
                strip_speaker_prefix: false,
                multi_line: None,
                speaker_label: None,
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PreprocessingStep, RoiRect};

    fn good_preset() -> Preset {
        Preset {
            rois: vec![RoiPreset {
                name: "subtitle-bot".to_owned(),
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
                multi_line: None,
                speaker_label: None,
            }],
        }
    }

    #[test]
    fn good_preset_validates() {
        assert!(good_preset().validate().is_ok());
    }

    #[test]
    fn default_preset_validates() {
        assert!(Preset::default().validate().is_ok());
    }

    #[test]
    fn empty_roi_name_fails() {
        let mut p = good_preset();
        p.rois[0].name = "".to_owned();
        assert!(matches!(p.validate(), Err(SettingsError::RoiNameEmpty)));
    }

    #[test]
    fn legacy_preset_json_with_settings_key_drops_it() {
        // Old blobs persisted a `settings: {...}` block; new `Preset` ignores it.
        let json = r#"{
            "rois": [{
                "name": "roi",
                "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
                "preprocessing": [],
                "strip_speaker_prefix": false
            }],
            "settings": {
                "sound": {"playback_speed": 1.3},
                "ocr": {"match_strategy": "typewriter"}
            }
        }"#;
        let p: Preset = serde_json::from_str(json).expect("legacy preset parses");
        p.validate().expect("legacy preset validates");
    }
}
