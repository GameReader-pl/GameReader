mod app_storage;
mod app_update;
mod bindings;
mod commands;
mod dir_move;
mod error;
mod image_data_url;
mod library_events;
mod library_paths;
mod main_window;
mod mem_diag;
mod ocr;
mod overlay_failure;
mod overlay_rois;
mod overlay_status;
mod pack_builder_events;
mod pack_work;
mod portal_lifecycle;
mod repository_events;
mod roi_edit;
mod session_events;
mod settings_runtime;
mod sfx;
mod shortcuts;
mod speed;
mod startup_database;
mod startup_runtime;
mod storage_migration;
mod tray;
mod volume;

pub mod export_bindings {
    pub use crate::bindings::export_ts;
}

pub use crate::main_window::MainWindowController;

use tauri::Manager;

use bindings::build_specta;
use gr_logging::{LogConfig, LogHandles};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    startup_runtime::install();
    let builder = build_specta();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(builder.invoke_handler())
        // Main-window X-button rules:
        //   - During a session, or idle with `minimize_to_tray=true`: destroy
        //     the window and stay in the tray, so the session / egui overlay
        //     keeps running.
        //   - Idle with `minimize_to_tray=false`: quit explicitly via
        //     `app.exit(0)`, which the `RunEvent::ExitRequested` handler below
        //     distinguishes from an incidental last-window-closed exit.
        .on_window_event(|window, event| {
            if window.label() != main_window::MAIN_LABEL {
                return;
            }
            let tauri::WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let app = window.app_handle();
            let session_active = app
                .try_state::<settings_runtime::SessionActive>()
                .is_some_and(|state| state.is_active());
            let minimize_to_tray = app
                .try_state::<settings_runtime::MinimizeToTray>()
                .is_some_and(|state| state.get());
            api.prevent_close();
            // Minimize-to-tray only matters while a session is running. Without a
            // session the X button always exits the app; during a session it
            // exits only if the tray option is disabled.
            if session_active && minimize_to_tray {
                if let Some(controller) = app.try_state::<MainWindowController>() {
                    controller.dismiss();
                }
                return;
            }
            app.exit(0);
        })
        .setup(move |app| {
            builder.mount_events(app);

            // Where this install keeps its files (classic vs Microsoft Store). Resolved
            // before anything creates a directory, so a Store install's one-time move
            // out of redirected AppData never finds a half-created destination.
            let mut storage = app_storage::AppStorage::detect(app.handle())?;
            let migration = storage_migration::migrate_legacy_store_data(&mut storage);

            // Logging must come up next so the rest of setup is observable and
            // any panic from here on is captured to a crash file.
            let log_dir = storage.log_dir().to_path_buf();
            std::fs::create_dir_all(&log_dir)
                .map_err(|e| format!("failed to create app log dir: {e}"))?;
            let sessions_log_dir = storage.sessions_dir();
            std::fs::create_dir_all(&sessions_log_dir)
                .map_err(|e| format!("failed to create sessions log dir: {e}"))?;
            gr_logging::install_panic_hook(log_dir.clone());
            let logging: LogHandles = gr_logging::init(LogConfig {
                log_dir,
                sessions_dir: sessions_log_dir,
                is_dev_build: cfg!(debug_assertions),
                // Start conservative; raised below once settings are loaded.
                developer_mode: false,
                retention_days: 14,
            });
            let reload = logging.reload.clone();
            app.manage(logging);

            tracing::info!(
                install = ?storage.kind(),
                root = %storage.root().display(),
                "starting GameReader backend"
            );
            if let Some(reason) = storage.detection_warning() {
                tracing::warn!(
                    %reason,
                    "could not determine the package identity; using the classic layout"
                );
            }
            migration.log();

            let db_path = storage.data_dir();
            let duck_journal = storage.duck_journal_path();
            app.manage(storage);
            std::fs::create_dir_all(&db_path)
                .map_err(|e| format!("failed to create gamereader data dir: {e}"))?;

            // If a previous run was killed mid-duck it never restored the volumes it
            // lowered, and Windows persists those — put them back before anything else
            // can duck. Almost always a no-op; costs one `stat` when there is no journal.
            gr_os::recover_ducked_volumes(&duck_journal);

            let startup_database::StartupDatabase { db, settings } =
                startup_database::open(db_path)?;
            reload.set_developer_mode(settings.developer.developer_mode);

            app.manage(db);
            app.manage(reload);

            // Mirror `minimize_to_tray` so the window-event hook can read it
            // synchronously. Updated by `update_system_settings`.
            app.manage(settings_runtime::MinimizeToTray::new(
                settings.system.minimize_to_tray,
            ));
            app.manage(settings_runtime::SessionActive::default());
            app.manage(pack_work::PackWork::default());

            // Shortcut status is created before any backend can fail so the
            // frontend has a queryable pending/unsupported state even while
            // the portal registration dialog is still open.
            let shortcut_status = shortcuts::ShortcutStatusStore::new(
                app.app_handle().clone(),
                shortcuts::initial_status(&settings.shortcuts),
            );
            app.manage(std::sync::Arc::clone(&shortcut_status));
            app.manage(shortcuts::NativeShortcuts::default());
            app.manage(shortcuts::SessionScopeWatch::default());

            // Operational overlay status is created before the presenter so a
            // capability-less session still has a queryable reason, and a
            // failure discovered while the main window is destroyed survives
            // until a recreated webview asks for the snapshot.
            let platform_capabilities = gr_os::platform_capabilities();
            let overlay_initial = if platform_capabilities.external_overlay_supported {
                gr_core::OverlayOperationalStatus::new(gr_core::OverlayRuntimeState::Idle)
            } else {
                gr_core::OverlayOperationalStatus::unavailable(
                    platform_capabilities
                        .external_overlay_reason
                        .clone()
                        .unwrap_or_else(|| {
                            "the external overlay is not available on this platform".to_owned()
                        }),
                )
            };
            let overlay_status = overlay_status::OverlayStatusStore::new(
                app.app_handle().clone(),
                overlay_initial,
            );
            app.manage(std::sync::Arc::clone(&overlay_status));

            app.manage(session_events::new_shared_session());
            // Native ownership of a consumed portal source. Managed alongside
            // the session so teardown and startup rollback can return the exact
            // handle without depending on the webview that started it. The
            // release sink emits the terminal frontend event.
            app.manage(portal_lifecycle::PortalSessionLifecycle::new(
                std::sync::Arc::new(session_events::TauriPortalReleaseSink::new(
                    app.handle().clone(),
                )),
            ));

            // Backend clip preview for the pack-builder Audio step (lazy device open).
            app.manage(commands::pack_content::PreviewPlayer::new());

            // Slot for the running session's periodic memory sampler (diagnostics).
            app.manage(mem_diag::SharedMemSampler::default());

            // Voice-pack loader, constructed once and shared so its parse cache
            // (zip central directory + subtitles.json) survives across sessions
            // — the first session start pays the parse, later starts are instant.
            // Honors the user-configurable library path (`library_paths::resolve`).
            let library_root =
                library_paths::resolve(app.handle(), settings.library.library_path.as_deref())?;
            app.manage(std::sync::Arc::new(gr_library::ZipVoicePackLoader::new(
                library_root,
            )));

            // Shared HTTP adapters for repository fetch/download, built lazily
            // on first use (repo command or startup refresh below) so an
            // offline-only session with no configured repositories never pays
            // for the reqwest client / TLS setup.
            app.manage(commands::repositories::SharedRepoHttp::new());

            // OCR provider: build the three-task pipeline once at startup, manage
            // it as shared state for `start_session` (B.13.1) and a status
            // forwarder that emits `provider-error` events when the engine is
            // missing (B.13.2).
            let initial_ocr = settings.ocr.clone();
            let rois: std::sync::Arc<dyn gr_core::OverlayRoiSource> =
                match tauri::async_runtime::block_on(async {
                    tauri::async_runtime::spawn_blocking(move || ocr::build(initial_ocr))
                        .await
                        .map_err(|e| format!("ocr::build join failed: {e}"))?
                }) {
                    Ok(handles) => {
                        let app_handle = app.app_handle().clone();
                        ocr::spawn_status_forwarder(
                            app_handle,
                            handles.status_tx.subscribe(),
                        );
                        let rois = handles.provider.clone();
                        app.manage(handles.provider);
                        app.manage(handles.detector);
                        app.manage(handles.recognizer);
                        tracing::info!("OCR provider initialized");
                        rois
                    }
                    Err(error) => {
                        tracing::warn!(%error, "OCR provider failed to initialize");
                        std::sync::Arc::new(overlay_rois::EmptyOverlayRois)
                    }
                };
            let app_handle = app.app_handle().clone();
            // The presenter's window is created lazily by `Overlay::session_started`
            // and destroyed by `Overlay::session_stopped` — nothing to warm up here.
            // Linux claims the overlay for native X11 or a Wayland session with a
            // reachable XWayland display; a compositor-less X11 session or a
            // Wayland sandbox without the X11 socket gets a precise capability
            // reason. With no managed overlay, session start/stop already treat
            // the state as optional.
            if platform_capabilities.external_overlay_supported {
                // Asynchronous renderer failures (context activation, surface
                // presentation) are discovered on the overlay thread. Route
                // them through the controller's lifecycle — not straight into
                // the status store — so visibility, trackers and the retained
                // failure stay consistent and the frontend's Retry really
                // rebuilds the window. The sink only enqueues (it runs on the
                // renderer thread); the relay task applies the failure on the
                // async runtime.
                let (failure_sink, render_failures) = overlay_failure::channel();
                let presenter: std::sync::Arc<dyn gr_core::OverlayPresenter> = match settings
                    .overlay
                    .mode
                {
                    gr_core::OverlayMode::External => {
                        // On Wayland the overlay is an X11 override-redirect window
                        // on XWayland. winit would otherwise prefer Wayland because
                        // both display variables are present, and an xdg_toplevel
                        // cannot provide placement, stacking, or click-through.
                        let (presenter, roi_edits) =
                            gr_overlay_external::EguiOverlayPresenter::new_with_failure_sink(
                                gr_os::overlay_requires_xwayland(),
                                failure_sink,
                            );
                        roi_edit::spawn_consumer(app_handle.clone(), roi_edits);
                        std::sync::Arc::new(presenter)
                    }
                    gr_core::OverlayMode::Internal => {
                        unreachable!("internal overlay mode is rejected by settings validation")
                    }
                };
                let overlay = gr_overlay::Overlay::new(
                    gr_overlay::OverlayDeps {
                        presenter,
                        geometry: gr_os::target_geometry(),
                        rois,
                        status: overlay_status,
                    },
                    settings.overlay.clone(),
                );
                tauri::async_runtime::spawn(overlay_failure::run(
                    overlay.clone(),
                    render_failures,
                ));
                app.manage(overlay);
                tracing::info!(
                    xwayland = gr_os::overlay_requires_xwayland(),
                    "overlay initialized"
                );
            } else {
                tracing::info!(
                    reason = platform_capabilities
                        .external_overlay_reason
                        .as_deref()
                        .unwrap_or("the platform did not provide a reason"),
                    "external overlay unavailable on this platform"
                );
            }

            shortcuts::register_all(app.app_handle(), &settings.shortcuts, &shortcut_status);

            // Main-window controller — owns the destroy/recreate cycle for
            // the `"main"` webview so session start/stop and tray actions
            // can coordinate.
            app.manage(MainWindowController::new(app_handle.clone()));

            app_update::init(app.handle());

            if let Err(e) = tray::setup_tray(app) {
                tracing::warn!(error = %e, "failed to setup system tray");
            }
            // Refresh all repository catalogs on startup, in the background so it
            // never blocks window creation.
            let db_for_refresh = app.state::<gr_db::Database>().inner().clone();
            let app_handle_for_refresh = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                match db_for_refresh.repositories().list().await {
                    Ok(repos) => {
                        let http_cell =
                            app_handle_for_refresh.state::<commands::repositories::SharedRepoHttp>();
                        let http = http_cell.get_or_init(commands::repositories::RepoHttp::new);
                        for repo in repos.iter().filter(|repo| repo.enabled) {
                            if let Err(e) =
                                commands::repositories::refresh_one(&db_for_refresh, http, repo)
                                    .await
                            {
                                tracing::warn!(repository_id = %repo.id, error = %e, "startup refresh failed");
                            }
                        }
                    }
                    Err(e) => tracing::warn!(error = %e, "could not list repositories for refresh"),
                }
            });

            tracing::info!("backend initialized");

            let output = gr_audio::OutputPreference::default();
            let sound = settings.sound;
            output.set(sound.output_device_id);
            let sfx_runtime = sfx::SfxRuntime {
                enabled: sound.sfx_enabled,
                volume: sound.sfx_volume,
            };
            app.manage(sfx::SfxState::new(sfx_runtime, output.clone()));
            app.manage(output);
            Ok(())
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(crash = true, %error, "fatal: tauri runtime failed to build");
            std::process::exit(1);
        }
    };

    app.run(move |_app_handle, event| {
        // Tauri's auto-exit fires `RunEvent::ExitRequested` once the last
        // webview window is destroyed. The egui overlay is not a webview, so
        // during a session the only Tauri window *is* the main one —
        // `start_session` removes it (parks and hides the page on Linux,
        // destroys it on other platforms), and `minimize_to_tray` lets the user
        // X-button it away.
        // Both would otherwise take the process down. Tauri distinguishes the
        // two cases for us: `code` is `None` for that incidental last-window
        // exit and `Some` only when something called `AppHandle::exit` (the
        // tray's "Wyłącz GameReader", the X button with
        // `minimize_to_tray=false`). Keep the process alive in the tray for the
        // former; the window is *intentionally* gone or parked, so we do NOT
        // recreate it — `stop_session` brings the UI back.
        if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
            if code.is_none() {
                api.prevent_exit();
                tracing::info!("blocked tauri auto-exit; keeping app alive in the tray");
            }
        }
    });
}
