use crate::error::command_error;
use crate::session_events::SharedSession;
use crate::settings_runtime::MinimizeToTray;
use gr_core::{
    AllSettings, DeveloperSettings, OverlaySettings, ShortcutsSettings, SoundSettings,
    SystemSettings,
};
use gr_db::Database;
use gr_logging::LogReloadHandle;
use gr_overlay::Overlay;
use tauri::{AppHandle, Manager, State};

/// Available playback endpoint, identified independently of its display name.
#[derive(Debug, serde::Serialize, specta::Type)]
pub struct AudioOutputDevice {
    /// Stable host-qualified device ID saved in sound settings.
    pub id: String,
    /// Human-readable endpoint name.
    pub name: String,
}

/// Lists available output endpoints without opening an audio stream.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn list_audio_output_devices() -> Result<Vec<AudioOutputDevice>, String> {
    tokio::task::spawn_blocking(|| {
        gr_audio::output_devices().map(|devices| {
            devices
                .into_iter()
                .map(|(id, name)| AudioOutputDevice { id, name })
                .collect()
        })
    })
    .await
    .map_err(command_error)?
}

#[tauri::command]
#[specta::specta]
pub async fn get_all_settings(state: State<'_, Database>) -> Result<AllSettings, String> {
    let mut settings = state.settings().load_all().await.map_err(command_error)?;
    let binding_count = settings.shortcuts.bindings.len();
    settings.shortcuts.ensure_all_actions();
    let backfilled = settings.shortcuts.bindings.len() != binding_count;
    let healed = settings.shortcuts.heal_stale_defaults();
    if backfilled || healed {
        settings.shortcuts = state
            .settings()
            .update_shortcuts(settings.shortcuts)
            .await
            .map_err(command_error)?;
    }
    Ok(settings)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, minimize_to_tray))]
pub async fn update_system_settings(
    state: State<'_, Database>,
    minimize_to_tray: State<'_, MinimizeToTray>,
    s: SystemSettings,
) -> Result<SystemSettings, String> {
    s.validate().map_err(command_error)?;
    let saved = state
        .settings()
        .update_system(s)
        .await
        .map_err(command_error)?;
    // Push into the mirror so the synchronous X-button rule sees the fresh
    // value without an extra DB round-trip.
    minimize_to_tray.set(saved.minimize_to_tray);
    tracing::info!(
        check_updates_automatically = saved.check_updates_automatically,
        minimize_to_tray = saved.minimize_to_tray,
        destroy_window_on_session_start = saved.destroy_window_on_session_start,
        suppress_last_subtitle_replay = saved.suppress_last_subtitle_replay,
        "system settings updated"
    );
    Ok(saved)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, session, app))]
pub async fn update_sound_settings(
    state: State<'_, Database>,
    session: State<'_, SharedSession>,
    app: AppHandle,
    s: SoundSettings,
) -> Result<SoundSettings, String> {
    s.validate().map_err(command_error)?;
    let saved = state
        .settings()
        .update_sound(s)
        .await
        .map_err(command_error)?;
    app.state::<gr_audio::OutputPreference>()
        .set(saved.output_device_id.clone());
    // Refresh the synchronous sfx runtime mirror so every `play_by_name` call
    // picks up the new global toggle/volume immediately.
    if let Some(sfx_state) = app.try_state::<crate::sfx::SfxState>() {
        *sfx_state.runtime.lock() = crate::sfx::SfxRuntime {
            enabled: saved.sfx_enabled,
            volume: saved.sfx_volume,
        };
    }
    // Push into the running session so the sliders take effect without a restart.
    // `volume`, `audio_ducking` and `mute_level` are all non-pack-overridable (see
    // `effective_sound`), so the saved global values are already the effective ones —
    // the pack merge does not need re-running. `playback_speed` is per-pack now
    // (see `crate::speed::nudge`), so this command never touches it. No sound is
    // played here — slider drags fire this repeatedly, so the up/down sounds
    // belong to the keyboard shortcuts (`volume::nudge` / `speed::nudge`) which
    // fire per discrete step.
    if let Some(game) = session.lock().await.as_ref() {
        game.session.set_volume(saved.volume).await;
        game.session
            .set_ducking(saved.audio_ducking, saved.mute_level)
            .await;
    }
    tracing::info!(
        volume = saved.volume,
        audio_ducking = saved.audio_ducking,
        mute_level = saved.mute_level,
        "sound settings updated"
    );
    Ok(saved)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, overlay))]
pub async fn update_overlay_settings(
    state: State<'_, Database>,
    overlay: State<'_, Overlay>,
    s: OverlaySettings,
) -> Result<OverlaySettings, String> {
    s.validate().map_err(command_error)?;
    let saved = state
        .settings()
        .update_overlay(s)
        .await
        .map_err(command_error)?;
    overlay.settings_changed(saved.clone()).await;
    tracing::info!(
        enabled = saved.enabled,
        mode = ?saved.mode,
        "overlay settings updated"
    );
    Ok(saved)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, reload))]
pub async fn update_developer_settings(
    state: State<'_, Database>,
    reload: State<'_, LogReloadHandle>,
    s: DeveloperSettings,
) -> Result<DeveloperSettings, String> {
    s.validate().map_err(command_error)?;
    let saved = state
        .settings()
        .update_developer(s)
        .await
        .map_err(command_error)?;
    // Reflect the new developer-mode value in the live log filter immediately.
    reload.set_developer_mode(saved.developer_mode);
    tracing::info!(
        developer_mode = saved.developer_mode,
        "developer mode updated"
    );
    Ok(saved)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, state))]
pub async fn update_shortcuts_settings(
    app: AppHandle,
    state: State<'_, Database>,
    s: ShortcutsSettings,
) -> Result<ShortcutsSettings, String> {
    s.validate().map_err(command_error)?;
    let saved = state
        .settings()
        .update_shortcuts(s)
        .await
        .map_err(command_error)?;
    crate::shortcuts::reregister(&app, &saved);
    tracing::info!(bindings = saved.bindings.len(), "shortcuts updated");
    Ok(saved)
}
