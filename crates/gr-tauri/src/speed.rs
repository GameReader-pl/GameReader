use gr_core::{
    effective_sound, layer_pack_settings, PackIdentity, PackOverrides, SoundSettings,
    VoicePackSettings,
};
use gr_db::Database;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

use crate::session_events::SharedSession;

static NUDGE_LOCK: Mutex<()> = Mutex::const_new(());

/// How much a single shortcut step changes the base playback speed.
const SPEED_STEP: f32 = 0.05;

/// Nudges the **active session's** base playback speed by one shortcut step
/// and writes it back as that pack's user override — playback speed is a
/// per-pack setting (see `PackSoundOverrides`), not a global one, so there is
/// no global speed to nudge without a running session.
pub async fn nudge(app: AppHandle, delta: i16) -> Result<f32, String> {
    let _guard = NUDGE_LOCK.lock().await;

    let session = app.state::<SharedSession>();
    let session_guard = session.lock().await;
    let Some(active) = session_guard.as_ref() else {
        return Err("no active session to adjust speed for".to_owned());
    };
    let voice_pack_id = active.session.voice_pack_id();

    let db = app.state::<Database>();
    let pack = db
        .voice_packs()
        .find_by_id(voice_pack_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "active voice pack no longer installed".to_owned())?;
    let pack_identity = PackIdentity::from_pack(pack.manifest_id, pack.id);

    let mut user_overrides = db
        .pack_overrides()
        .load(pack_identity)
        .await
        .map_err(|error| error.to_string())?;

    let global_sound = db
        .settings()
        .load_sound()
        .await
        .map_err(|error| error.to_string())?;
    let layered = layer_pack_settings(pack.settings.as_ref(), user_overrides.settings.as_ref());
    let effective = effective_sound(&global_sound, layered.sound.as_ref());
    let new_speed = nudged_speed(effective.playback_speed, delta);
    user_overrides = merge_nudged_speed(user_overrides, new_speed, pack.settings.as_ref());

    let saved = db
        .pack_overrides()
        .save(pack_identity, user_overrides)
        .await
        .map_err(|error| error.to_string())?;
    let saved_speed = saved
        .settings
        .and_then(|s| s.sound)
        .and_then(|s| s.playback_speed)
        .unwrap_or(new_speed);

    // Push the live base speed into the running session so the shortcut takes
    // effect immediately.
    active.session.set_playback_speed(saved_speed).await;

    // Play the tempo feedback sound from `resources/sfx/` (one shared asset
    // for both directions; anti-spam in `sfx::play_by_name` stops stacking).
    drop(session_guard);
    crate::sfx::play_by_name(&app, "speed", 0.7);

    Ok(saved_speed)
}

fn nudged_speed(speed: f32, delta: i16) -> f32 {
    let step = SPEED_STEP * f32::from(delta);
    (speed + step).clamp(
        SoundSettings::PLAYBACK_SPEED_MIN,
        SoundSettings::PLAYBACK_SPEED_MAX,
    )
}

/// Writes `new_speed` into `user_overrides`' sound section, then drops the
/// override entirely if it turns out to be redundant with the pack author's
/// own `settings.json` (matching `commands::pack_overrides::update_pack_settings_override`
/// so nudging back onto the shipped value doesn't get badged "Twoje" or pin
/// against a future pack update). Pure core of [`nudge`], split out so the
/// merge logic can be tested without a database or a running session.
fn merge_nudged_speed(
    mut user_overrides: PackOverrides,
    new_speed: f32,
    pack_settings: Option<&VoicePackSettings>,
) -> PackOverrides {
    let mut user_sound = user_overrides
        .settings
        .as_ref()
        .and_then(|s| s.sound.clone())
        .unwrap_or_default();
    user_sound.playback_speed = Some(new_speed);
    let mut user_settings = user_overrides.settings.take().unwrap_or_default();
    user_settings.sound = Some(user_sound);
    user_settings.drop_redundant(pack_settings);
    user_overrides.settings = (!user_settings.is_empty()).then_some(user_settings);
    user_overrides
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{PackHookOverrides, PackSoundOverrides};

    #[test]
    fn nudge_clamps_to_speed_bounds() {
        assert_eq!(nudged_speed(1.8, 5), SoundSettings::PLAYBACK_SPEED_MAX);
        assert_eq!(nudged_speed(0.8, -5), SoundSettings::PLAYBACK_SPEED_MIN);
        assert_eq!(nudged_speed(1.0, 1), 1.05);
        assert_eq!(nudged_speed(1.0, -1), 0.95);
    }

    #[test]
    fn nudge_zero_delta_is_a_no_op() {
        assert_eq!(nudged_speed(1.2, 0), 1.2);
    }

    #[test]
    fn nudge_stays_exactly_at_the_boundary_without_overshoot() {
        // One more step down from the minimum must not undershoot below it.
        assert_eq!(
            nudged_speed(SoundSettings::PLAYBACK_SPEED_MIN, -1),
            SoundSettings::PLAYBACK_SPEED_MIN
        );
        assert_eq!(
            nudged_speed(SoundSettings::PLAYBACK_SPEED_MAX, 1),
            SoundSettings::PLAYBACK_SPEED_MAX
        );
    }

    #[test]
    fn merge_creates_a_fresh_override_when_none_existed() {
        let merged = merge_nudged_speed(PackOverrides::default(), 1.3, None);
        let sound = merged.settings.unwrap().sound.unwrap();
        assert_eq!(sound.playback_speed, Some(1.3));
    }

    #[test]
    fn merge_preserves_other_sound_and_settings_fields() {
        let existing = PackOverrides {
            settings: Some(VoicePackSettings {
                sound: Some(PackSoundOverrides {
                    playback_speed: Some(1.1),
                    max_catch_up_speed: Some(1.5),
                }),
                ocr: None,
                hook: Some(PackHookOverrides {
                    match_strategy: Some(gr_core::HookMatchStrategy::WholeText),
                }),
            }),
            preset: None,
        };
        let merged = merge_nudged_speed(existing, 1.4, None);
        let settings = merged.settings.unwrap();
        let sound = settings.sound.unwrap();
        assert_eq!(sound.playback_speed, Some(1.4));
        // max_catch_up_speed is untouched by a speed nudge.
        assert_eq!(sound.max_catch_up_speed, Some(1.5));
        assert!(settings.hook.is_some());
    }

    #[test]
    fn merge_drops_override_entirely_when_it_lands_back_on_the_author_value() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.25),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        let merged = merge_nudged_speed(PackOverrides::default(), 1.25, Some(&author));
        assert!(merged.settings.is_none());
    }

    #[test]
    fn merge_keeps_override_when_it_differs_from_the_author() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.0),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        let merged = merge_nudged_speed(PackOverrides::default(), 1.25, Some(&author));
        assert_eq!(
            merged.settings.unwrap().sound.unwrap().playback_speed,
            Some(1.25)
        );
    }
}
