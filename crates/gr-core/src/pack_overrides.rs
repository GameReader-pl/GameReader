use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::Preset;
use crate::{SettingsError, VoicePackSettings};

/// User-authored overrides for an installed pack, layered on top of the
/// pack author's own `settings.json` / `preset.json` at session start (see
/// [`crate::layer_pack_settings`]).
///
/// `preset` is a **full replacement** of the pack's ROI set when present —
/// ROIs are an ordered list, and a field-wise merge of two lists has no
/// sane semantics, unlike the section-wise merge used for `settings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct PackOverrides {
    /// User overrides for pack-authored sound/OCR/HOOK tuning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<VoicePackSettings>,
    /// User-edited ROI preset, replacing the pack-authored one wholesale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
}

impl PackOverrides {
    /// Validates the `settings` section (delegating to
    /// [`VoicePackSettings::validate`]) and the `preset` section (delegating
    /// to [`Preset::validate`]) when present.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if let Some(settings) = &self.settings {
            settings.validate()?;
        }
        if let Some(preset) = &self.preset {
            preset.validate()?;
        }
        Ok(())
    }

    /// `true` when neither section carries an override.
    pub fn is_empty(&self) -> bool {
        self.settings
            .as_ref()
            .is_none_or(VoicePackSettings::is_empty)
            && self.preset.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_empty() {
        assert!(PackOverrides::default().is_empty());
    }

    #[test]
    fn validate_succeeds_for_default() {
        PackOverrides::default().validate().unwrap();
    }
}
