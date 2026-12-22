use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gr_audio::{NoopAudioDucking, RodioAudioEngine};
use gr_core::{
    effective, effective_sound, layer_pack_settings, AllSettings, AudioDucking, CaptureTarget,
    DuckingScope, MatchingMode, PackIdentity, SessionError, SessionEventSink, SessionId,
    SubtitleProvider, SubtitleSource, VoicePackId, VoicePackSettings,
};
use gr_db::Database;
use gr_hook::{HookConfig, HookSubtitleProvider};
use gr_library::ZipVoicePackLoader;
use gr_logging::LogHandles;
use gr_session::{GameSession, SessionDeps};
use tauri::{AppHandle, Manager, State};

use crate::commands::plugins::to_hook_arch;
use crate::error::command_error;
use crate::ocr::SharedOcr;
use crate::portal_lifecycle::{PortalSessionLifecycle, PortalTransition};
use crate::session_events::{ActiveSession, SessionState, SharedSession, TauriEventSink};

/// Resolves a bundled hook resource subdirectory (`runtime` / `injectors`), staged under
/// `<resources>/hook/` by `bundle.resources` in production. Plugins are no longer bundled;
/// they are installed/imported into the app data dir.
///
/// In `tauri dev` the bundler hasn't copied resources next to the dev binary, so we fall
/// back (debug builds only) to the xtask staging dir in the workspace target tree
/// (`cargo run -p xtask -- build-hook` → `target/hook-resources/hook/`).
fn hook_dir(app: &AppHandle, sub: &str) -> Result<PathBuf, String> {
    let resource = app
        .path()
        .resource_dir()
        .map_err(|e| format!("failed to resolve resource dir: {e}"))?
        .join("hook")
        .join(sub);
    if resource.exists() {
        return Ok(resource);
    }

    #[cfg(debug_assertions)]
    {
        let dev = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/hook-resources/hook")
            .join(sub);
        if dev.exists() {
            return Ok(dev);
        }
    }

    Ok(resource)
}

/// Owning process of a window capture target, or `None` for a non-window target or
/// a window that has gone. The single hwnd → pid resolution, shared by HOOK
/// injection and ducking scope so the two cannot drift.
fn window_target_pid(target: &CaptureTarget) -> Option<u32> {
    let CaptureTarget::Window { hwnd, .. } = target else {
        return None;
    };
    gr_os::process_id_for_window(*hwnd)
}

/// Resolve the HOOK target process id from the chosen capture target. HOOK injects into a
/// specific game process, so a window must be selected — the pid is taken directly from
/// that window's owner. Monitor/primary targets can't identify a single process and are
/// rejected.
fn hook_target_pid(target: &CaptureTarget) -> Result<u32, String> {
    let CaptureTarget::Window { title, .. } = target else {
        return Err("HOOK requires selecting the game's window as the capture target".to_owned());
    };
    if !gr_os::platform_capabilities().hooks_supported {
        return Err("HOOK is not supported on this platform".to_owned());
    }
    window_target_pid(target)
        .ok_or_else(|| format!("could not resolve the target process for window `{title}`"))
}

/// Which processes this session may attenuate, derived from what the user chose to
/// capture. A whole display means "everything except us"; a single window means only
/// that window's process — the HOOK case lands here too, since it always captures the
/// game's window (see [`hook_target_pid`]).
///
/// Returns `None` when a window target's process cannot be resolved. Ducking is then
/// skipped entirely: falling back to a display-wide duck would attenuate every unrelated
/// app, which is exactly what picking a window is meant to avoid.
fn ducking_scope(target: &CaptureTarget) -> Option<DuckingScope> {
    let CaptureTarget::Window { title, .. } = target else {
        return Some(DuckingScope::AllOthers);
    };
    let Some(pid) = window_target_pid(target) else {
        tracing::warn!(
            title,
            "could not resolve the target process; ducking disabled"
        );
        return None;
    };
    Some(DuckingScope::Process { pid })
}

/// Rejects provider/target combinations the running adapter cannot honour.
/// Pure so the backend gate can be tested without Tauri state or a pack.
fn validate_session_request(
    source: SubtitleSource,
    target: Option<&CaptureTarget>,
    capabilities: gr_core::PlatformCapabilities,
) -> Result<(), String> {
    if source == SubtitleSource::Hook && !capabilities.hooks_supported {
        return Err("HOOK subtitle capture is not supported on this platform".to_owned());
    }
    if matches!(target, Some(CaptureTarget::Device { .. }))
        && !capabilities.capture_devices_supported
    {
        return Err("capture cards are not supported on this platform".to_owned());
    }
    if matches!(target, Some(CaptureTarget::Portal { .. }))
        && !capabilities.portal_capture_supported
    {
        return Err("portal capture is not supported on this platform".to_owned());
    }
    if capabilities.portal_capture_supported
        && !matches!(target, Some(CaptureTarget::Portal { .. }))
    {
        return Err(
            "select a screen or window through the system portal before starting the session"
                .to_owned(),
        );
    }
    Ok(())
}

/// Builds the ducker for this session's capture target.
///
/// Deliberately independent of `SoundSettings::audio_ducking` and `mute_level`: both are
/// live, driven into the audio thread by `GameSession::set_ducking`, so a ducker is armed
/// even when ducking starts switched off. Only the scope is fixed for the session's
/// lifetime, because it follows the capture target the user picked at start.
fn build_ducking(app: &AppHandle, target: &CaptureTarget) -> Arc<dyn AudioDucking> {
    let Some(scope) = ducking_scope(target) else {
        return Arc::new(NoopAudioDucking);
    };
    gr_os::new_audio_ducking(scope, Some(crate::app_storage::of(app).duck_journal_path()))
}

/// Plays the session lifecycle sound for `which` (`"on"` / `"off"`) from the
/// project's `resources/sfx/` folder, on a thread so the session start/stop
/// path is never blocked on the audio device. Missing asset or folder is
/// silently ignored.
fn play_session_sound(app: &AppHandle, which: &str) {
    crate::sfx::play_by_name(app, which, 0.7);
}

/// A session that finished starting but has not been installed yet.
struct StartedSession {
    session: GameSession,
    log_guard: gr_logging::SessionLogGuard,
    pack_name: String,
    destroy_window_on_session_start: bool,
}

/// Loads the pack and runs the ordered session pipeline.
///
/// Every fallible step after the portal claim lives here, so [`start_session`]
/// has exactly one rollback branch that returns the consumed capture source.
#[allow(clippy::too_many_arguments)] // Composition-root wiring, not public API.
async fn start_session_owned(
    app: &AppHandle,
    db: &Database,
    voice_pack_id: VoicePackId,
    source: SubtitleSource,
    resolved_target: CaptureTarget,
    subtitle_language: Option<String>,
) -> Result<StartedSession, String> {
    // Read author settings from the installed artifact, as the reset command does.
    let mut pack = db
        .voice_packs()
        .find_by_id(voice_pack_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| command_error(SessionError::VoicePackNotFound(voice_pack_id)))?;
    let root = crate::library_paths::library_root(app, db).await?;
    pack = tokio::task::spawn_blocking(move || {
        gr_library::reload_pack_author_settings(&root, &mut pack).map_err(command_error)?;
        Ok::<_, String>(pack)
    })
    .await
    .map_err(command_error)??;
    pack.subtitle_language = subtitle_language;
    tracing::Span::current().record("pack_id", tracing::field::display(pack.id));
    let pack_name = pack.name.as_str().to_owned();

    // Three-layer resolution: domain defaults < pack-authored settings.json <
    // user's own per-pack tuning, keyed on the stable manifest id. Pack
    // installation/deletion clears this user layer.
    let pack_identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let user_overrides = db
        .pack_overrides()
        .load(pack_identity)
        .await
        .map_err(command_error)?;
    let layered_pack_settings =
        layer_pack_settings(pack.settings.as_ref(), user_overrides.settings.as_ref());
    let effective_preset = user_overrides.preset.as_ref().or(pack.preset.as_ref());

    let mut settings = db.settings().load_all().await.map_err(command_error)?;
    let dir = crate::library_paths::resolve(app, settings.library.library_path.as_deref())?;

    settings = merge_pack_settings(settings, &layered_pack_settings, source);
    let destroy_window_on_session_start = settings.system.destroy_window_on_session_start;

    // Mint the session id and register a per-session log writer *before* the
    // session starts so the very first tracing event emitted by the session
    // (status changes, detection, etc.) is captured. The guard is moved into
    // `ActiveSession` and dropped alongside the wrapped `GameSession`.
    let session_id = SessionId::new();
    let log_guard = {
        let logging = app.state::<LogHandles>();
        let sessions_dir = crate::app_storage::of(app).sessions_dir();
        std::fs::create_dir_all(&sessions_dir)
            .map_err(|e| format!("failed to create sessions dir: {e}"))?;
        logging
            .session_logs
            .register(&sessions_dir, *session_id.as_uuid())
            .map_err(|e| format!("failed to register session log: {e}"))?
    };
    let log_path = log_guard.path().to_path_buf();
    tracing::info!(
        session_id = %session_id,
        log_path = %log_path.display(),
        "session log writer registered"
    );

    let ducking = build_ducking(app, &resolved_target);
    let engine = Arc::new(RodioAudioEngine::new(
        settings.sound.clone(),
        ducking,
        app.state::<gr_audio::OutputPreference>().inner().clone(),
    ));
    let provider: Arc<dyn SubtitleProvider> = match source {
        SubtitleSource::Ocr => {
            let preset_body =
                effective_preset.ok_or_else(|| "this voice pack has no OCR preset".to_owned())?;
            let shared = app
                .try_state::<SharedOcr>()
                .ok_or_else(|| "OCR provider is unavailable".to_owned())?;
            let detector = app
                .try_state::<gr_ocr::SharedDetector>()
                .ok_or_else(|| "OCR detector is unavailable".to_owned())?;
            let recognizer = app
                .try_state::<gr_ocr::SharedRecognizer>()
                .ok_or_else(|| "OCR recognizer is unavailable".to_owned())?;
            let models_dir = crate::commands::dev_preview::engine::resolve_models_dir(app)
                .ok_or_else(|| "OCR models not found".to_owned())?;
            crate::commands::dev_preview::engine::ensure_loaded(
                detector.inner(),
                recognizer.inner(),
                &models_dir,
            )
            .map_err(|e| e.to_string())?;
            // The MNN engines are the single largest OCR-session consumer — not
            // the ~15 MB weights, but the per-session tensor arenas that grow to
            // the largest input shape seen and never shrink until the engine is
            // dropped. Log the resident set right after they load.
            crate::mem_diag::log_memory("session_start:ocr_models_loaded");
            shared.inner().set_settings(settings.ocr.clone()).await;
            shared
                .inner()
                .activate_with_target(preset_body.clone(), resolved_target.clone())
                .await;
            Arc::new(gr_ocr::OcrSubtitleProviderAdapter::with_capture_target(
                shared.inner().clone(),
                resolved_target.clone(),
            ))
        }
        SubtitleSource::Hook => {
            let plugin = pack
                .plugin
                .as_ref()
                .ok_or_else(|| "this voice pack has no HOOK plugin".to_owned())?;

            // The HOOK target process is the owner of the chosen capture window.
            let pid = hook_target_pid(&resolved_target)?;

            Arc::new(HookSubtitleProvider::new(HookConfig {
                plugin_dll: dir.join(&plugin.dll_path),
                arch: to_hook_arch(plugin.arch),
                pid,
                label: pack.name.as_str().to_owned(),
                runtime_dir: hook_dir(app, "runtime")?,
                injector_dir: hook_dir(app, "injectors")?,
                payloads: crate::app_storage::of(app).hook_payloads(),
            }))
        }
    };
    let events: Arc<dyn SessionEventSink> = Arc::new(TauriEventSink::new(app.clone()));

    // Forward the session-started event (log_path is already known) so the UI
    // can resolve the log file even before the first status event arrives.
    events.session_started(session_id, log_path.clone());

    // Reuse the process-wide loader (managed in `lib.rs`) so its parse cache is
    // shared: only the first session start pays the zip/subtitles parse.
    let loader: State<'_, Arc<ZipVoicePackLoader>> = app.state();
    let matching = resolve_matching_mode(source, &settings, &layered_pack_settings);
    // Kept alongside `deps` so the error path below can announce the session
    // as ended without an `ActiveSession` ever having been installed — the
    // only other emitter of `session_ended` is `GameSession::stop`, which
    // never runs if `start` itself fails.
    let events_for_error = Arc::clone(&events);
    let deps = SessionDeps {
        loader: loader.inner().clone(),
        engine,
        provider,
        events,
        source,
        capture_target: resolved_target,
        matching,
        suppress_last_subtitle_replay: settings.system.suppress_last_subtitle_replay,
        session_id,
    };

    let game = match GameSession::start(pack, deps).await {
        Ok(game) => game,
        Err(error) => {
            release_session_resources(app).await;
            events_for_error.session_ended(session_id);
            return Err(command_error(error));
        }
    };

    Ok(StartedSession {
        session: game,
        log_guard,
        pack_name,
        destroy_window_on_session_start,
    })
}

/// Starts a game session from a **self-containing** voice pack: loads the pack
/// (with its embedded OCR preset / HOOK plugin), brings up the audio engine, and
/// starts the chosen subtitle provider. Progress and detections are delivered
/// via events.
///
/// A portal capture target is consumed by this call: once accepted, the exact
/// handle is owned by the native session lifecycle and released on a failed
/// start or on teardown, even if the webview has been destroyed.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)] // Tauri command: args are injected State + request params.
#[tracing::instrument(
    skip(app, db, session),
    fields(pack_id = tracing::field::Empty, source = tracing::field::debug(source), capture_target = tracing::field::Empty)
)]
pub async fn start_session(
    app: AppHandle,
    db: State<'_, Database>,
    session: State<'_, SharedSession>,
    mem_sampler: State<'_, crate::mem_diag::SharedMemSampler>,
    voice_pack_id: VoicePackId,
    source: SubtitleSource,
    capture_target: Option<CaptureTarget>,
    subtitle_language: Option<String>,
) -> Result<(), String> {
    // Refuse unsupported providers/targets before loading a pack, resolving a
    // process, extracting a plugin or touching any session resource. The
    // frontend mirrors this with the capabilities command, but a direct command
    // call must fail here too.
    validate_session_request(
        source,
        capture_target.as_ref(),
        gr_os::platform_capabilities(),
    )?;

    let lifecycle = app.state::<PortalSessionLifecycle>();
    // One start/stop/picker transition at a time. The guard is held through
    // provider preparation and installation so a concurrent stop
    // (tray/Home/command) or portal picker cannot tear down a half-started
    // session or release/replace its capture stream.
    let mut transition = lifecycle.begin_transition().await;

    let mut guard = session.lock().await;
    if guard.is_some() || transition.session_is_active() {
        return Err(command_error(SessionError::AlreadyRunning));
    }
    // Baseline before we load anything heavy, so later phases show their deltas.
    crate::mem_diag::log_memory("session_start:begin");

    let resolved_target = capture_target.unwrap_or(CaptureTarget::Primary);
    tracing::Span::current().record(
        "capture_target",
        tracing::field::display(format!("{:?}", resolved_target)),
    );

    // Take ownership before any fallible work: if the webview disappears while
    // the start is running, no page is left to release an idle selection. The
    // admission flag stays set through teardown, so picker/idle-close requests
    // queue behind the transition instead of sampling the empty session slot.
    // A failed preparation releases the exact handle and emits its terminal
    // event through the same helper.
    let (started, admission) = transition
        .run_admitted_start(
            Some(&resolved_target),
            || {
                start_session_owned(
                    &app,
                    db.inner(),
                    voice_pack_id,
                    source,
                    resolved_target.clone(),
                    subtitle_language,
                )
            },
            "session start failed",
        )
        .await?;

    crate::shortcuts::session_started(&app, &resolved_target);
    if let Some(overlay) = app.try_state::<gr_overlay::Overlay>() {
        overlay.session_started(resolved_target, source).await;
    }
    tracing::info!(?source, "session started");
    *guard = Some(ActiveSession {
        session: started.session,
        log_guard: started.log_guard,
        admission,
    });
    set_session_active(&app, Some(&started.pack_name));
    // Remove the main window when the session starts (if enabled in settings)
    // so only the overlay (and tray) remain visible. On Linux the page is
    // parked on about:blank and the window hidden; the Tauri runtime keeps the
    // WebKit context's process alive after a destroy, so this reuses one
    // process without paying for a live hidden frontend. See
    // `MainWindowController`.
    if started.destroy_window_on_session_start {
        if let Some(controller) = app.try_state::<crate::MainWindowController>() {
            controller.dismiss();
        }
    }
    // Full resident set now that models + pack + audio are up, then begin
    // periodic sampling so steady-state usage (and any growth) is visible.
    crate::mem_diag::log_memory("session_start:running");
    mem_sampler.start();
    play_session_sound(&app, "on");
    Ok(())
}

/// Stops the active session (if any), freeing the voice pack and audio device.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub async fn stop_session(app: AppHandle) -> Result<(), String> {
    stop_active_session(&app).await
}

/// The full session teardown: stops the session, releases the OCR models and
/// voice-pack cache, closes the overlay, and restores the tray + main window.
///
/// Shared by the `stop_session` command, the tray's "Zatrzymaj sesję" entry and
/// the native Home shortcut so all paths reclaim the same resources — including
/// the exact consumed portal handle — while the main window may be destroyed.
pub(crate) async fn stop_active_session(app: &AppHandle) -> Result<(), String> {
    stop_active_session_with_outcome(app).await.1
}

/// Stops the active session and reports whether one was active.
///
/// The take and the teardown happen under the same lifecycle transition, so an
/// old stop can never overlap a newer start and close its portal stream. The
/// Home shortcut needs the bool to decide whether it stopped anything.
pub(crate) async fn stop_active_session_with_outcome(
    app: &AppHandle,
) -> (bool, Result<(), String>) {
    let lifecycle = app.state::<PortalSessionLifecycle>();
    let transition = lifecycle.begin_transition().await;
    let active = take_active_session(app).await;
    let was_active = active.is_some();
    let result = teardown_session(app, active, transition).await;
    (was_active, result)
}

/// Removes the live session from shared state. Callers hold the lifecycle
/// transition, so no start, stop, picker or idle close can interleave with
/// this decision — including while the session slot is empty during shutdown.
async fn take_active_session(app: &AppHandle) -> Option<ActiveSession> {
    app.state::<SharedSession>().lock().await.take()
}

/// Tears down a session removed by [`take_active_session`]; with `None` it
/// still runs the shared overlay/tray/window restoration.
///
/// The transition is held until the overlay/tray/window restoration finishes,
/// so an idle picker or close queued behind teardown cannot observe a partially
/// restored app.
async fn teardown_session(
    app: &AppHandle,
    active: Option<ActiveSession>,
    mut transition: PortalTransition<'_>,
) -> Result<(), String> {
    crate::shortcuts::session_stopped(app).await;
    let mem_sampler = app.state::<crate::mem_diag::SharedMemSampler>();
    if let Some(ActiveSession {
        session: game,
        log_guard,
        admission,
    }) = active
    {
        tracing::info!("session stop requested");
        mem_sampler.stop();
        crate::mem_diag::log_memory("session_stop:begin");
        // `stop` cooperatively shuts the provider down and awaits its tasks, so
        // by the time it returns no OCR task is still touching the model slots.
        // The lifecycle releases the exact portal handle only after that future
        // resolves and keeps the session admission set for the whole window, so
        // a picker or idle close cannot slip into the empty session slot. This
        // is the only owner that survives webview destruction.
        transition
            .stop_provider_and_release(admission, game.stop(), "session stopped")
            .await;
        // Drop `log_guard` here so the log flushes and the entry is removed
        // from the global registry. `GameSession::stop` already emitted the
        // `SessionEnded` event on the way out.
        drop(log_guard);

        release_session_resources(app).await;

        // Force mimalloc to return the just-freed pages to the OS now, instead
        // of waiting for its background purge, so RSS drops promptly. The FFI
        // call has no safety preconditions (mi_collect is always callable).
        #[allow(unsafe_code)]
        unsafe {
            libmimalloc_sys::mi_collect(true)
        };
        // Resident set after freeing the models + pack and reclaiming pages —
        // the diff from `session_stop:begin` shows how much the session held.
        crate::mem_diag::log_memory("session_stop:after_reclaim");
    }
    if let Some(overlay) = app.try_state::<gr_overlay::Overlay>() {
        overlay.session_stopped().await;
    }
    set_session_active(app, None);
    play_session_sound(app, "off");
    // Recreate the main window when a session ends so the UI returns to
    // its pre-session state — even if the user destroyed it during the
    // session and never opened it again.
    if let Some(controller) = app.try_state::<crate::MainWindowController>() {
        if let Err(error) = controller.recreate() {
            tracing::warn!(%error, "failed to recreate main window after session stop");
        }
    }
    Ok(())
}

async fn release_session_resources<R: tauri::Runtime>(app: &AppHandle<R>) {
    // Drop the MNN engines so idle RAM returns toward baseline. Their
    // session arenas (hundreds of MB after big frames) live on the C++ heap
    // and are only released by engine destruction — the stop command's
    // `mi_collect` cannot reclaim them. The slots are lazily reloaded on
    // the next session start or dev-preview call (~15 MB weights).
    if let Some(detector) = app.try_state::<gr_ocr::SharedDetector>() {
        *detector.lock() = None;
    }
    if let Some(recognizer) = app.try_state::<gr_ocr::SharedRecognizer>() {
        *recognizer.lock() = None;
    }
    tracing::info!("OCR models unloaded");

    // Release the app-lifetime OCR provider's per-session state (compiled
    // pipelines + frame-hash gates + active preset). Idempotent for HOOK.
    if let Some(ocr) = app.try_state::<SharedOcr>() {
        ocr.inner().deactivate().await;
    }

    // Drop the parsed voice-pack(s) held by the process-wide loader cache so
    // subtitle indexes don't stay resident until the next start.
    let loader: State<'_, Arc<ZipVoicePackLoader>> = app.state();
    loader.inner().clear();
    tracing::info!("OCR provider deactivated and voice-pack cache cleared");

    // MNN allocates its tensor arenas through glibc; the stop command's
    // `mi_collect(true)` only sees Rust allocations. Trim the C++ heap now that
    // the engines and pack cache are gone, so the freed arenas are returned
    // before the stop sample instead of remaining resident for the app's
    // lifetime.
    crate::mem_diag::reclaim_native_heap();
}

/// Publishes a session-liveness change to everything that mirrors it: the
/// synchronous flag the window-event hook reads, the tray's stop-session item,
/// and the tray tooltip. One writer per transition keeps them from drifting.
fn set_session_active(app: &AppHandle, pack_name: Option<&str>) {
    let active = pack_name.is_some();
    if let Some(state) = app.try_state::<crate::settings_runtime::SessionActive>() {
        state.set_active(active);
    }
    crate::tray::set_menu_session_active(app, active);
    crate::tray::set_session_label(app, pack_name);
}

/// Developer-only: injects a subtitle text into the running session so the audio pipeline
/// can be exercised while the OCR/HOOK providers are unimplemented. Requires developer
/// mode to be enabled in settings.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(db, session))]
pub async fn dev_emit_subtitle(
    db: State<'_, Database>,
    session: State<'_, SharedSession>,
    text: String,
) -> Result<(), String> {
    let settings = db.settings().load_all().await.map_err(command_error)?;
    if !settings.developer.developer_mode {
        return Err("developer mode is disabled".to_owned());
    }
    let guard = session.lock().await;
    let active = guard
        .as_ref()
        .ok_or_else(|| command_error(SessionError::NotRunning))?;
    let text_len = text.len();
    active.session.inject(text).map_err(command_error)?;
    tracing::debug!(text_len, "dev subtitle injected");
    Ok(())
}

/// Returns the live session's status and identity, or `None` if no session is active.
/// Used by the frontend to re-hydrate the UI after a navigation without losing state.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(session))]
pub async fn get_session_state(
    session: State<'_, SharedSession>,
) -> Result<Option<SessionState>, String> {
    tracing::debug!("session state queried");
    let guard = session.lock().await;
    Ok(guard.as_ref().map(|active| SessionState {
        status: active.session.status(),
        voice_pack_id: active.session.voice_pack_id(),
        voice_pack_name: active.session.voice_pack_name().to_owned(),
        source: active.session.source(),
        session_id: active.session_id(),
        log_path: active.log_path(),
    }))
}

/// Merges the layered pack settings (author `settings.json` topped with the
/// user's own per-pack tuning — see [`layer_pack_settings`]) onto the global
/// `AllSettings` for this session. Unconditional: with per-pack settings the
/// user always controls the outcome directly (via their own override or by
/// leaving the pack author's value alone), so there is no separate global
/// opt-out gate any more.
fn merge_pack_settings(
    mut settings: AllSettings,
    layered: &VoicePackSettings,
    source: SubtitleSource,
) -> AllSettings {
    settings.sound = effective_sound(&settings.sound, layered.sound.as_ref());
    if source == SubtitleSource::Ocr {
        settings.ocr = effective(&settings.ocr, layered.ocr.as_ref());
    }
    settings
}

/// Resolves the subtitle-matching mode from the already-merged `settings`
/// (OCR) or the layered pack settings (HOOK).
fn resolve_matching_mode(
    source: SubtitleSource,
    settings: &AllSettings,
    layered: &VoicePackSettings,
) -> MatchingMode {
    match source {
        SubtitleSource::Ocr => MatchingMode::for_ocr(
            settings.ocr.match_strategy,
            Duration::from_millis(u64::from(settings.ocr.capture_interval)),
        ),
        SubtitleSource::Hook => layered
            .hook
            .as_ref()
            .and_then(|h| h.match_strategy)
            .unwrap_or_default()
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::settings::{MatchStrategy, PackOcrOverrides, PackSoundOverrides};
    use gr_core::HookMatchStrategy;
    use gr_core::PackHookOverrides;

    fn base_settings() -> AllSettings {
        let mut s = AllSettings::default();
        s.ocr.match_strategy = MatchStrategy::WholeText;
        s
    }

    // ---- window_target_pid / hook_target_pid / ducking_scope ----
    //
    // `hwnd: 0` is an invalid window handle: `GetWindowThreadProcessId`
    // returns 0 for it (Win32 fails closed rather than crashing), so these
    // exercise the "process could not be resolved" branches deterministically
    // without needing a real live window.

    #[test]
    fn window_target_pid_is_none_for_non_window_targets() {
        assert_eq!(window_target_pid(&CaptureTarget::Primary), None);
        assert_eq!(window_target_pid(&CaptureTarget::Monitor { id: 1 }), None);
    }

    #[test]
    #[cfg(windows)]
    fn window_target_pid_is_none_for_an_invalid_hwnd() {
        let target = CaptureTarget::Window {
            hwnd: 0,
            title: "nope".to_owned(),
        };
        assert_eq!(window_target_pid(&target), None);
    }

    #[test]
    fn hook_target_pid_rejects_non_window_targets() {
        let err = hook_target_pid(&CaptureTarget::Primary).unwrap_err();
        assert!(err.contains("HOOK requires selecting"), "got: {err}");
        let err = hook_target_pid(&CaptureTarget::Monitor { id: 3 }).unwrap_err();
        assert!(err.contains("HOOK requires selecting"), "got: {err}");
    }

    #[test]
    #[cfg(windows)]
    fn hook_target_pid_reports_an_unresolvable_window() {
        let target = CaptureTarget::Window {
            hwnd: 0,
            title: "Game Window".to_owned(),
        };
        let err = hook_target_pid(&target).unwrap_err();
        assert!(err.contains("Game Window"), "got: {err}");
    }

    #[test]
    fn ducking_scope_uses_all_others_for_display_targets() {
        assert_eq!(
            ducking_scope(&CaptureTarget::Primary),
            Some(DuckingScope::AllOthers)
        );
        assert_eq!(
            ducking_scope(&CaptureTarget::Monitor { id: 2 }),
            Some(DuckingScope::AllOthers)
        );
    }

    #[test]
    #[cfg(windows)]
    fn ducking_scope_is_none_when_the_window_process_cannot_be_resolved() {
        let target = CaptureTarget::Window {
            hwnd: 0,
            title: "nope".to_owned(),
        };
        assert_eq!(ducking_scope(&target), None);
    }

    fn windows_capabilities() -> gr_core::PlatformCapabilities {
        gr_core::PlatformCapabilities {
            hooks_supported: true,
            portal_capture_supported: false,
            capture_devices_supported: true,
            audio_ducking_supported: true,
            external_overlay_supported: true,
            external_overlay_reason: None,
        }
    }

    fn linux_capabilities() -> gr_core::PlatformCapabilities {
        gr_core::PlatformCapabilities {
            hooks_supported: false,
            portal_capture_supported: true,
            capture_devices_supported: false,
            audio_ducking_supported: false,
            external_overlay_supported: false,
            external_overlay_reason: Some("test Linux session has no overlay".to_owned()),
        }
    }

    #[test]
    fn linux_rejects_hooks_before_any_target_or_process_work() {
        let error = validate_session_request(
            SubtitleSource::Hook,
            Some(&CaptureTarget::Portal {
                id: "portal-1".into(),
                name: "Monitor".into(),
            }),
            linux_capabilities(),
        )
        .unwrap_err();
        assert!(error.contains("not supported"), "{error}");
    }

    #[test]
    fn linux_requires_a_portal_target_even_for_ocr() {
        let error =
            validate_session_request(SubtitleSource::Ocr, None, linux_capabilities()).unwrap_err();
        assert!(error.contains("system portal"), "{error}");
        let error = validate_session_request(
            SubtitleSource::Ocr,
            Some(&CaptureTarget::Primary),
            linux_capabilities(),
        )
        .unwrap_err();
        assert!(error.contains("system portal"), "{error}");
        assert!(validate_session_request(
            SubtitleSource::Ocr,
            Some(&CaptureTarget::Portal {
                id: "portal-1".into(),
                name: "Monitor".into(),
            }),
            linux_capabilities(),
        )
        .is_ok());
    }

    #[test]
    fn unsupported_devices_and_portal_targets_are_rejected_on_windows() {
        let device = CaptureTarget::Device {
            id: "card".into(),
            name: "Card".into(),
        };
        assert!(validate_session_request(
            SubtitleSource::Ocr,
            Some(&device),
            windows_capabilities()
        )
        .is_ok());
        assert!(validate_session_request(
            SubtitleSource::Ocr,
            Some(&CaptureTarget::Portal {
                id: "portal".into(),
                name: "Monitor".into(),
            }),
            windows_capabilities(),
        )
        .is_err());
        assert!(validate_session_request(
            SubtitleSource::Hook,
            Some(&device),
            linux_capabilities()
        )
        .is_err());
    }

    fn pack_sound_and_ocr() -> VoicePackSettings {
        VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.4),
                ..Default::default()
            }),
            ocr: Some(PackOcrOverrides {
                capture_interval: Some(400),
                match_strategy: Some(MatchStrategy::Typewriter),
                ..Default::default()
            }),
            hook: None,
        }
    }

    fn pack_hook(strategy: HookMatchStrategy) -> VoicePackSettings {
        VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.4),
                ..Default::default()
            }),
            ocr: None,
            hook: Some(PackHookOverrides {
                match_strategy: Some(strategy),
            }),
        }
    }

    #[test]
    fn ocr_merges_sound_and_ocr() {
        let settings = base_settings();
        let merged = merge_pack_settings(settings, &pack_sound_and_ocr(), SubtitleSource::Ocr);
        assert_eq!(merged.sound.playback_speed, 1.4);
        assert_eq!(merged.ocr.capture_interval, 400);
        assert_eq!(merged.ocr.match_strategy, MatchStrategy::Typewriter);
    }

    #[test]
    fn hook_merges_sound_only() {
        let settings = base_settings();
        let merged = merge_pack_settings(
            settings.clone(),
            &pack_sound_and_ocr(),
            SubtitleSource::Hook,
        );
        assert_eq!(merged.sound.playback_speed, 1.4);
        assert_eq!(
            merged.ocr, settings.ocr,
            "OCR overrides must not apply for HOOK sessions"
        );
    }

    #[test]
    fn hook_wholetext_resolves_whole_text() {
        let settings = base_settings();
        let mode = resolve_matching_mode(
            SubtitleSource::Hook,
            &settings,
            &pack_hook(HookMatchStrategy::WholeText),
        );
        assert_eq!(mode, MatchingMode::WholeText);
    }

    #[test]
    fn hook_section_absent_falls_back_to_exact() {
        let settings = base_settings();
        let pack = VoicePackSettings::default();
        let mode = resolve_matching_mode(SubtitleSource::Hook, &settings, &pack);
        assert_eq!(mode, MatchingMode::Exact);
    }

    #[test]
    fn ocr_uses_global_match_strategy() {
        let mut settings = base_settings();
        settings.ocr.match_strategy = MatchStrategy::WholeText;
        let pack = VoicePackSettings::default();
        let mode = resolve_matching_mode(SubtitleSource::Ocr, &settings, &pack);
        assert_eq!(mode, MatchingMode::WholeText);
        settings.ocr.match_strategy = MatchStrategy::Typewriter;
        let mode = resolve_matching_mode(SubtitleSource::Ocr, &settings, &pack);
        assert_eq!(
            mode,
            MatchingMode::Typewriter {
                capture_interval: Duration::from_millis(u64::from(settings.ocr.capture_interval))
            }
        );
    }

    #[test]
    fn ocr_pack_overrides_match_strategy() {
        let mut settings = base_settings();
        settings.ocr.match_strategy = MatchStrategy::WholeText;
        let merged = merge_pack_settings(settings, &pack_sound_and_ocr(), SubtitleSource::Ocr);
        assert_eq!(merged.ocr.match_strategy, MatchStrategy::Typewriter);
        let mode = resolve_matching_mode(SubtitleSource::Ocr, &merged, &pack_sound_and_ocr());
        assert_eq!(
            mode,
            MatchingMode::Typewriter {
                capture_interval: Duration::from_millis(400)
            },
            "the pack's capture interval drives the typewriter idle window"
        );
    }

    #[test]
    fn ocr_starts_with_resolves_starts_with() {
        let mut settings = base_settings();
        settings.ocr.match_strategy = MatchStrategy::StartsWith;
        let pack = VoicePackSettings::default();
        let mode = resolve_matching_mode(SubtitleSource::Ocr, &settings, &pack);
        assert_eq!(mode, MatchingMode::StartsWith);
    }

    #[test]
    fn hook_starts_with_resolves_starts_with() {
        let settings = base_settings();
        let mode = resolve_matching_mode(
            SubtitleSource::Hook,
            &settings,
            &pack_hook(HookMatchStrategy::StartsWith),
        );
        assert_eq!(mode, MatchingMode::StartsWith);
    }

    #[test]
    fn user_override_wins_over_pack_author_in_full_pipeline() {
        // Author ships 1.4x + Typewriter; user only touched playback_speed.
        let author = pack_sound_and_ocr();
        let user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.1),
                ..Default::default()
            }),
            ocr: None,
            hook: None,
        };
        let layered = layer_pack_settings(Some(&author), Some(&user));
        let settings = base_settings();
        let merged = merge_pack_settings(settings, &layered, SubtitleSource::Ocr);
        assert_eq!(merged.sound.playback_speed, 1.1, "user speed wins");
        assert_eq!(
            merged.ocr.capture_interval, 400,
            "author's untouched capture_interval survives the layering"
        );
        assert_eq!(merged.ocr.match_strategy, MatchStrategy::Typewriter);
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod native_heap_release;
