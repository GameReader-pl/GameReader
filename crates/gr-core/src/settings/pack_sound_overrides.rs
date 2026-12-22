use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;
use crate::settings::sound_settings::SoundSettings;

/// Per-pack overrides for playback speed. Every field is `Option<T>` so a
/// pack can override any subset; the runtime merges by
/// `overrides.field.unwrap_or(global.field)` (see
/// [`crate::effective_sound_settings::effective_sound`]). Volume, ducking,
/// and mute level are not pack-controllable and stay on the user's own
/// [`super::SoundSettings`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct PackSoundOverrides {
    /// Override for [`SoundSettings::playback_speed`]. Validated against
    /// the same `0.8..=1.8` bounds as the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_speed: Option<f32>,
    /// Override for [`SoundSettings::max_catch_up_speed`]. Validated against
    /// the same `0.8..=1.8` bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_catch_up_speed: Option<f32>,
}

impl PackSoundOverrides {
    /// Validates each present speed field against [`SoundSettings::PLAYBACK_SPEED_MIN`]..=[`SoundSettings::PLAYBACK_SPEED_MAX`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        if let Some(speed) = self.playback_speed {
            if !(SoundSettings::PLAYBACK_SPEED_MIN..=SoundSettings::PLAYBACK_SPEED_MAX)
                .contains(&speed)
            {
                return Err(SettingsError::PlaybackSpeedOutOfRange { value: speed });
            }
        }
        if let Some(speed) = self.max_catch_up_speed {
            if !(SoundSettings::PLAYBACK_SPEED_MIN..=SoundSettings::PLAYBACK_SPEED_MAX)
                .contains(&speed)
            {
                return Err(SettingsError::PlaybackSpeedOutOfRange { value: speed });
            }
        }
        Ok(())
    }

    /// `true` when every override field is `None` — the import path skips
    /// persisting empty overrides.
    pub fn is_empty(&self) -> bool {
        self.playback_speed.is_none() && self.max_catch_up_speed.is_none()
    }

    /// Clears any field that matches the pack author's own value for it —
    /// picking the same speed the pack already ships with is not a real
    /// override, and storing one would wrongly badge the field "Twoje"
    /// instead of "Z paczki". `author: None` (pack ships no `settings.json`
    /// sound section) leaves every field as-is, since there is nothing to
    /// match against.
    pub fn drop_redundant(&mut self, author: Option<&PackSoundOverrides>) {
        let Some(author) = author else { return };
        if self.playback_speed == author.playback_speed {
            self.playback_speed = None;
        }
        if self.max_catch_up_speed == author.max_catch_up_speed {
            self.max_catch_up_speed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_empty() {
        assert!(PackSoundOverrides::default().is_empty());
    }

    #[test]
    fn validates_in_range() {
        PackSoundOverrides {
            playback_speed: Some(1.2),
            max_catch_up_speed: Some(1.6),
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn rejects_out_of_range_speed() {
        let bad = PackSoundOverrides {
            playback_speed: Some(2.5),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn drop_redundant_clears_fields_matching_author() {
        let author = PackSoundOverrides {
            playback_speed: Some(1.3),
            max_catch_up_speed: Some(1.5),
        };
        let mut user = PackSoundOverrides {
            playback_speed: Some(1.3),     // same as author -> redundant
            max_catch_up_speed: Some(1.6), // differs -> kept
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.playback_speed, None);
        assert_eq!(user.max_catch_up_speed, Some(1.6));
    }

    #[test]
    fn drop_redundant_leaves_fields_absent_from_author() {
        let author = PackSoundOverrides {
            playback_speed: None,
            max_catch_up_speed: None,
        };
        let mut user = PackSoundOverrides {
            playback_speed: Some(1.0),
            ..Default::default()
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.playback_speed, Some(1.0));
    }

    #[test]
    fn drop_redundant_no_author_is_a_no_op() {
        let mut user = PackSoundOverrides {
            playback_speed: Some(1.2),
            ..Default::default()
        };
        user.drop_redundant(None);
        assert_eq!(user.playback_speed, Some(1.2));
    }

    #[test]
    fn serde_skips_none_fields() {
        let json = serde_json::to_string(&PackSoundOverrides::default()).unwrap();
        assert_eq!(json, "{}");
        let back: PackSoundOverrides = serde_json::from_str(&json).unwrap();
        assert_eq!(back, PackSoundOverrides::default());
    }
}
