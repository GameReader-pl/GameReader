use gr_core::SoundSettings;
use gr_db::Database;
use gr_overlay::Overlay;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;
use tokio::sync::Mutex;

use crate::session_events::{SharedSession, VolumeChanged};

static NUDGE_LOCK: Mutex<()> = Mutex::const_new(());

pub async fn nudge(app: AppHandle, delta: i16) -> Result<u8, String> {
    let _guard = NUDGE_LOCK.lock().await;
    let db = app.state::<Database>();
    let mut sound = db
        .settings()
        .load_sound()
        .await
        .map_err(|error| error.to_string())?;
    sound.volume = nudged_volume(sound.volume, delta);
    sound.validate().map_err(|error| error.to_string())?;
    let saved = db
        .settings()
        .update_sound(sound)
        .await
        .map_err(|error| error.to_string())?;

    let session = app.state::<SharedSession>();
    if let Some(game) = session.lock().await.as_ref() {
        game.session.set_volume(saved.volume).await;
    }

    // Play the volume feedback sound from `resources/sfx/` (one shared asset
    // for both directions; anti-spam in `sfx::play_by_name` stops stacking).
    crate::sfx::play_by_name(&app, "vol", 0.7);

    if let Some(overlay) = app.try_state::<Overlay>() {
        // `flash_volume` applies the overlay's own enabled/show_volume gate.
        overlay.flash_volume(saved.volume).await;
    }
    // The SvelteKit overlay window is gone (egui replaced it) so the volume
    // event only needs to land on the main UI; the egui thread reads the
    // value from the scene it carries on every update.
    let event = VolumeChanged {
        volume: saved.volume,
    };
    event
        .emit_to(&app, crate::main_window::MAIN_LABEL)
        .map_err(|error| error.to_string())?;
    Ok(saved.volume)
}

fn nudged_volume(volume: u8, delta: i16) -> u8 {
    (i16::from(volume) + delta).clamp(0, i16::from(SoundSettings::VOLUME_MAX)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudge_clamps_to_sound_volume_bounds() {
        assert_eq!(nudged_volume(198, 5), SoundSettings::VOLUME_MAX);
        assert_eq!(nudged_volume(2, -5), 0);
        assert_eq!(nudged_volume(100, 5), 105);
    }

    #[test]
    fn nudge_zero_delta_is_a_no_op() {
        assert_eq!(nudged_volume(50, 0), 50);
    }

    #[test]
    fn nudge_stays_exactly_at_the_boundary_without_overshoot() {
        assert_eq!(nudged_volume(0, -1), 0);
        assert_eq!(
            nudged_volume(SoundSettings::VOLUME_MAX, 1),
            SoundSettings::VOLUME_MAX
        );
        assert_eq!(nudged_volume(0, 0), 0);
        assert_eq!(
            nudged_volume(SoundSettings::VOLUME_MAX, 0),
            SoundSettings::VOLUME_MAX
        );
    }

    #[test]
    fn nudge_handles_a_step_larger_than_the_full_range() {
        // Delta magnitudes bigger than the whole [0, VOLUME_MAX] range must
        // still clamp cleanly rather than wrapping through i16 arithmetic.
        assert_eq!(nudged_volume(50, -1000), 0);
        assert_eq!(nudged_volume(50, 1000), SoundSettings::VOLUME_MAX);
    }
}
