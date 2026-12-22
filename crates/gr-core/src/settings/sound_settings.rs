use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;

const VOLUME_MAX: u8 = 200;
/// Playback-speed bounds shared by the base speed and the catch-up ceiling.
/// 0.8–1.8 (80%–180%): below 0.8 speech drags, above 1.8 it stops being
/// intelligible even with pitch preserved.
pub const PLAYBACK_SPEED_MIN: f32 = 0.8;
pub const PLAYBACK_SPEED_MAX: f32 = 1.8;
const MUTE_LEVEL_MAX: u8 = 100;

fn default_max_catch_up_speed() -> f32 {
    1.2
}

/// Largest bounded queue the settings allow; `None` means unlimited.
const MAX_QUEUED_CLIPS_LIMIT: u8 = 3;

// `Option` so `null` can mean "unlimited" while a missing key (settings saved
// before the field existed) still gets the default limit.
#[allow(clippy::unnecessary_wraps)]
fn default_max_queued_clips() -> Option<u8> {
    Some(MAX_QUEUED_CLIPS_LIMIT)
}

fn default_sfx_enabled() -> bool {
    true
}

fn default_sfx_volume() -> u8 {
    70
}

/// Audio playback settings, shared between the global settings and a per-pack
/// override ([`crate::settings::PackSoundOverrides`]).
///
/// Speed is decided per clip by the audio engine: the first line of a burst
/// plays at `playback_speed` (the base), and every follow-up line that arrives
/// while audio is still playing or queued plays at `max_catch_up_speed`, so
/// audio keeps pace with the on-screen subtitles during a dialogue change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SoundSettings {
    /// Stable output-device ID for session audio and UI effects. `None` follows
    /// the system default; an unavailable selection temporarily uses the default.
    #[serde(default)]
    pub output_device_id: Option<String>,
    /// Master volume in `[0, 200]`. Values above 100 amplify (a soft-clipper
    /// keeps the engine from clipping).
    pub volume: u8,
    /// Base playback speed (`0.8..=1.8`). The tempo of the first line of a burst.
    pub playback_speed: f32,
    /// Tempo for follow-up lines that arrive while audio is still playing or
    /// queued (`0.8..=1.8`). Clamped up to `playback_speed` if set below it.
    #[serde(default = "default_max_catch_up_speed", alias = "queue_playback_speed")]
    pub max_catch_up_speed: f32,
    /// How many clips may wait behind the line being read: `Some(1..=3)`, or
    /// `None` for no limit. When a new line arrives with the queue full, the
    /// oldest waiting clip is dropped so the reader keeps up with the screen.
    #[serde(default = "default_max_queued_clips")]
    pub max_queued_clips: Option<u8>,
    /// Whether to duck the system audio while a session is active.
    pub audio_ducking: bool,
    /// Ducker duck level in `[0, 100]` (percent attenuation when triggered).
    pub mute_level: u8,
    /// Whether the UI sfx system is enabled at all (clicks, dialogs, errors,
    /// volume/tempo feedback, download/import chimes). A global kill-switch for
    /// every non-session sound.
    #[serde(default = "default_sfx_enabled")]
    pub sfx_enabled: bool,
    /// Master volume for UI sfx in `[0, 100]`, shared by every `resources/sfx/`
    /// effect (clicks, dialogs, errors, volume/tempo feedback).
    #[serde(default = "default_sfx_volume")]
    pub sfx_volume: u8,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            output_device_id: None,
            volume: 100,
            playback_speed: 1.0,
            max_catch_up_speed: default_max_catch_up_speed(),
            max_queued_clips: default_max_queued_clips(),
            audio_ducking: true,
            mute_level: 30,
            sfx_enabled: default_sfx_enabled(),
            sfx_volume: default_sfx_volume(),
        }
    }
}

impl SoundSettings {
    /// Maximum master volume (amplification ceiling).
    pub const VOLUME_MAX: u8 = VOLUME_MAX;
    /// Largest bounded clip queue (`max_queued_clips`); `None` is unlimited.
    pub const MAX_QUEUED_CLIPS_LIMIT: u8 = MAX_QUEUED_CLIPS_LIMIT;
    /// Minimum playback speed shared with [`super::PackSoundOverrides`].
    pub const PLAYBACK_SPEED_MIN: f32 = PLAYBACK_SPEED_MIN;
    /// Maximum playback speed shared with [`super::PackSoundOverrides`].
    pub const PLAYBACK_SPEED_MAX: f32 = PLAYBACK_SPEED_MAX;
    /// Maximum attenuation percentage for [`Self::mute_level`].
    pub const MUTE_LEVEL_MAX: u8 = MUTE_LEVEL_MAX;
    /// Maximum volume for UI sfx.
    pub const SFX_VOLUME_MAX: u8 = 100;

    /// Volume other applications are held at while ducked, as a factor in
    /// `0.0..=1.0`. The complement of `mute_level`, which is an *attenuation*
    /// percentage: 0% leaves other apps alone, 100% silences them.
    ///
    /// Takes the raw level rather than `&self` so live-update paths that only
    /// carry the slider value share this one definition with session start.
    #[must_use]
    pub fn duck_level(mute_level: u8) -> f32 {
        1.0 - f32::from(mute_level.min(MUTE_LEVEL_MAX)) / 100.0
    }

    /// Validates volume / playback_speed / max_catch_up_speed / mute_level
    /// ranges. Returns the first violation as a [`SettingsError`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self
            .output_device_id
            .as_ref()
            .is_some_and(|id| id.trim().is_empty() || id.len() > 4096)
        {
            return Err(SettingsError::Constraint("invalid output device ID".into()));
        }
        if self.volume > VOLUME_MAX {
            return Err(SettingsError::VolumeOutOfRange { value: self.volume });
        }
        if !(Self::PLAYBACK_SPEED_MIN..=Self::PLAYBACK_SPEED_MAX).contains(&self.playback_speed) {
            return Err(SettingsError::PlaybackSpeedOutOfRange {
                value: self.playback_speed,
            });
        }
        if !(Self::PLAYBACK_SPEED_MIN..=Self::PLAYBACK_SPEED_MAX).contains(&self.max_catch_up_speed)
        {
            return Err(SettingsError::PlaybackSpeedOutOfRange {
                value: self.max_catch_up_speed,
            });
        }
        if self
            .max_queued_clips
            .is_some_and(|limit| !(1..=MAX_QUEUED_CLIPS_LIMIT).contains(&limit))
        {
            return Err(SettingsError::Constraint(
                "max_queued_clips must be 1..=3 or unlimited".into(),
            ));
        }
        if self.mute_level > MUTE_LEVEL_MAX {
            return Err(SettingsError::MuteLevelOutOfRange {
                value: self.mute_level,
            });
        }
        if self.sfx_volume > Self::SFX_VOLUME_MAX {
            return Err(SettingsError::MuteLevelOutOfRange {
                value: self.sfx_volume,
            });
        }
        Ok(())
    }

    /// Resets both tempo fields to their code defaults.
    ///
    /// Speed is tuned per voice pack, so these global fields are the fallback
    /// under a pack's own tuning and have no UI of their own. Persisting them
    /// would freeze whatever the default was when the database was created;
    /// the repository pins them on every load and save so the code default
    /// stays the single source of truth.
    pub fn pin_code_owned_tempo(&mut self) {
        let defaults = Self::default();
        self.playback_speed = defaults.playback_speed;
        self.max_catch_up_speed = defaults.max_catch_up_speed;
    }

    /// Clamps both speed fields into the valid `0.8..=1.8` range. Used when
    /// loading persisted values that predate the tightened bounds so an old
    /// out-of-range value loads instead of failing validation.
    pub fn clamp_speeds(&mut self) {
        self.playback_speed = self
            .playback_speed
            .clamp(Self::PLAYBACK_SPEED_MIN, Self::PLAYBACK_SPEED_MAX);
        self.max_catch_up_speed = self
            .max_catch_up_speed
            .clamp(Self::PLAYBACK_SPEED_MIN, Self::PLAYBACK_SPEED_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_valid() {
        SoundSettings::default().validate().unwrap();
    }

    #[test]
    fn output_device_selection_roundtrips_and_resets() {
        let mut settings = SoundSettings {
            output_device_id: Some("wasapi:headphones".into()),
            ..Default::default()
        };
        settings.validate().unwrap();
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<SoundSettings>(&json).unwrap(),
            settings
        );
        settings.output_device_id = None;
        settings.validate().unwrap();
    }

    #[test]
    fn rejects_blank_and_oversized_output_device_ids() {
        for id in [" ".to_owned(), "a".repeat(4097)] {
            let settings = SoundSettings {
                output_device_id: Some(id),
                ..Default::default()
            };
            assert!(settings.validate().is_err());
        }
    }

    #[test]
    fn rejects_speed_below_min() {
        let s = SoundSettings {
            playback_speed: 0.5,
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(SettingsError::PlaybackSpeedOutOfRange { .. })
        ));
    }

    #[test]
    fn rejects_max_catch_up_above_range() {
        let s = SoundSettings {
            max_catch_up_speed: 2.0,
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(SettingsError::PlaybackSpeedOutOfRange { .. })
        ));
    }

    #[test]
    fn pin_code_owned_tempo_restores_the_code_defaults() {
        let mut s = SoundSettings {
            playback_speed: 1.5,
            max_catch_up_speed: 1.7,
            volume: 42,
            ..Default::default()
        };
        s.pin_code_owned_tempo();
        let defaults = SoundSettings::default();
        assert_eq!(s.playback_speed, defaults.playback_speed);
        assert_eq!(s.max_catch_up_speed, defaults.max_catch_up_speed);
        assert_eq!(s.volume, 42, "editable fields are untouched");
    }

    #[test]
    fn clamp_speeds_pulls_into_range() {
        let mut s = SoundSettings {
            playback_speed: 0.5,
            max_catch_up_speed: 2.5,
            ..Default::default()
        };
        s.clamp_speeds();
        assert_eq!(s.playback_speed, 0.8);
        assert_eq!(s.max_catch_up_speed, 1.8);
        s.validate().unwrap();
    }

    #[test]
    fn old_json_without_new_fields_deserializes_with_defaults() {
        let json = r#"{
            "volume": 100,
            "playback_speed": 1.0,
            "queue_playback_speed": 1.5,
            "audio_ducking": false,
            "mute_level": 50
        }"#;
        let s: SoundSettings = serde_json::from_str(json).unwrap();
        assert_eq!(
            s.max_catch_up_speed, 1.5,
            "a pre-rename queue_playback_speed value must carry over via alias, not reset to the default"
        );
        assert!(s.sfx_enabled);
        assert_eq!(s.output_device_id, None);
    }

    #[test]
    fn duck_level_is_the_complement_of_mute_level() {
        assert_eq!(SoundSettings::duck_level(0), 1.0);
        assert_eq!(SoundSettings::duck_level(50), 0.5);
        assert_eq!(SoundSettings::duck_level(100), 0.0);
        // Out-of-range values saturate instead of producing a negative factor.
        assert_eq!(SoundSettings::duck_level(255), 0.0);
    }

    #[test]
    fn bounds_exposed_as_associated_consts() {
        assert_eq!(SoundSettings::VOLUME_MAX, 200);
        assert_eq!(SoundSettings::PLAYBACK_SPEED_MIN, 0.8);
        assert_eq!(SoundSettings::PLAYBACK_SPEED_MAX, 1.8);
        assert_eq!(SoundSettings::MUTE_LEVEL_MAX, 100);
    }
}
