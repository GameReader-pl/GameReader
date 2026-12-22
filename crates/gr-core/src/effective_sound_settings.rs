use crate::settings::{PackSoundOverrides, SoundSettings};

/// Merges a global [`SoundSettings`] with optional [`PackSoundOverrides`]
/// into the effective settings used by the runtime.
///
/// Only `playback_speed` and `max_catch_up_speed` are pack-controllable;
/// `volume`, `audio_ducking`, and `mute_level` always come from `global`.
/// Each override field is taken if `Some`, otherwise the global value is kept —
/// a missing `overrides` (or a missing field within it) always falls back to the
/// user's own setting, never a hardcoded default.
#[must_use]
pub fn effective_sound(
    global: &SoundSettings,
    overrides: Option<&PackSoundOverrides>,
) -> SoundSettings {
    let Some(overrides) = overrides else {
        return global.clone();
    };
    SoundSettings {
        playback_speed: overrides.playback_speed.unwrap_or(global.playback_speed),
        max_catch_up_speed: overrides
            .max_catch_up_speed
            .unwrap_or(global.max_catch_up_speed),
        ..global.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_overrides_returns_global() {
        let g = SoundSettings::default();
        let e = effective_sound(&g, None);
        assert_eq!(e, g);
    }

    #[test]
    fn partial_overrides_take_precedence() {
        let g = SoundSettings::default();
        let ov = PackSoundOverrides {
            playback_speed: Some(1.4),
            ..Default::default()
        };
        let e = effective_sound(&g, Some(&ov));
        assert_eq!(e.playback_speed, 1.4);
        assert_eq!(e.max_catch_up_speed, g.max_catch_up_speed);
        assert_eq!(e.volume, g.volume);
    }

    #[test]
    fn all_overrides_taken() {
        let g = SoundSettings::default();
        let ov = PackSoundOverrides {
            playback_speed: Some(1.2),
            max_catch_up_speed: Some(1.6),
        };
        let e = effective_sound(&g, Some(&ov));
        assert_eq!(e.playback_speed, 1.2);
        assert_eq!(e.max_catch_up_speed, 1.6);
    }
}
