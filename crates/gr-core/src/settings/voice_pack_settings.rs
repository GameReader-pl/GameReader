use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;
use crate::settings::pack_hook_overrides::PackHookOverrides;
use crate::settings::pack_ocr_overrides::PackOcrOverrides;
use crate::settings::pack_sound_overrides::PackSoundOverrides;

/// Top-level pack-authored overrides, stored at the zip root as `settings.json`
/// and applied at session start. Each section is independently optional — a
/// pack with none simply omits the file (or writes an empty object).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct VoicePackSettings {
    /// Per-pack sound overrides (playback speed / adaptive speed / catch-up ceiling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<PackSoundOverrides>,
    /// Per-pack OCR overrides (capture interval / adaptive capture / backoff / match strategy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr: Option<PackOcrOverrides>,
    /// Per-pack HOOK overrides (match strategy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<PackHookOverrides>,
}

impl VoicePackSettings {
    /// Validates each present section by delegating to its own `validate`.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if let Some(sound) = &self.sound {
            sound.validate()?;
        }
        if let Some(ocr) = &self.ocr {
            ocr.validate()?;
        }
        if let Some(hook) = &self.hook {
            hook.validate()?;
        }
        Ok(())
    }

    /// `true` when every section is either absent or itself empty. Used to
    /// skip persisting a redundant `settings.json` body.
    pub fn is_empty(&self) -> bool {
        self.sound.as_ref().is_none_or(PackSoundOverrides::is_empty)
            && self.ocr.as_ref().is_none_or(PackOcrOverrides::is_empty)
            && self.hook.as_ref().is_none_or(PackHookOverrides::is_empty)
    }

    /// Clears every field that matches the pack author's own `settings.json`
    /// value, and drops a section entirely once it has nothing left. Called
    /// by `update_pack_settings_override` before persisting the user's own
    /// override so picking the same value the pack already ships with does
    /// not get stored (and badged "Twoje") as if it were a real override.
    pub fn drop_redundant(&mut self, author: Option<&VoicePackSettings>) {
        if let Some(sound) = &mut self.sound {
            sound.drop_redundant(author.and_then(|a| a.sound.as_ref()));
            if sound.is_empty() {
                self.sound = None;
            }
        }
        if let Some(ocr) = &mut self.ocr {
            ocr.drop_redundant(author.and_then(|a| a.ocr.as_ref()));
            if ocr.is_empty() {
                self.ocr = None;
            }
        }
        if let Some(hook) = &mut self.hook {
            hook.drop_redundant(author.and_then(|a| a.hook.as_ref()));
            if hook.is_empty() {
                self.hook = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HookMatchStrategy;

    #[test]
    fn default_is_empty() {
        assert!(VoicePackSettings::default().is_empty());
    }

    #[test]
    fn validate_succeeds_for_default() {
        VoicePackSettings::default().validate().unwrap();
    }

    #[test]
    fn serde_roundtrips_all_sections() {
        let s = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.2),
                ..Default::default()
            }),
            ocr: Some(PackOcrOverrides {
                capture_interval: Some(300),
                adaptive_capture: Some(true),
                backoff_after_quiet_ticks: Some(20),
                backoff_max_interval_ms: Some(800),
                hold_skip_detection: None,
                hold_redetect_ticks: None,
                match_strategy: None,
                ..Default::default()
            }),
            hook: Some(PackHookOverrides {
                match_strategy: Some(HookMatchStrategy::WholeText),
            }),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: VoicePackSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn drop_redundant_clears_a_field_matching_the_author_and_keeps_others() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ocr: None,
            hook: None,
        };
        let mut user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),     // matches author -> dropped
                max_catch_up_speed: Some(1.6), // author unset -> kept
            }),
            ocr: Some(PackOcrOverrides {
                capture_interval: Some(400),
                ..Default::default()
            }),
            hook: None,
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.sound.as_ref().unwrap().playback_speed, None);
        assert_eq!(user.sound.as_ref().unwrap().max_catch_up_speed, Some(1.6));
        assert_eq!(user.ocr.as_ref().unwrap().capture_interval, Some(400));
    }

    #[test]
    fn drop_redundant_clears_the_whole_section_when_every_field_matches() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ocr: None,
            hook: None,
        };
        let mut user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ocr: None,
            hook: None,
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.sound, None, "an all-redundant section becomes None");
        assert!(user.is_empty());
    }

    #[test]
    fn drop_redundant_no_author_is_a_no_op() {
        let mut user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ocr: None,
            hook: None,
        };
        let before = user.clone();
        user.drop_redundant(None);
        assert_eq!(user, before);
    }
}
