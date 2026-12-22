use std::sync::Arc;

use gr_core::ShortcutAction;
use gr_overlay::Overlay;
use tauri::{AppHandle, Manager};

use crate::overlay_status::OverlayStatusStore;

/// Dispatches one shortcut action on the Tauri/application side.
pub(crate) fn dispatch(app: AppHandle, action: ShortcutAction) {
    match action {
        ShortcutAction::Skip => {
            tauri::async_runtime::spawn(async move {
                // While a session is starting `start_session` holds this lock;
                // a skip then must be a no-op, not a queued skip of its first clip.
                let session = app.state::<crate::session_events::SharedSession>();
                let Ok(guard) = session.try_lock() else {
                    return;
                };
                if let Some(active) = guard.as_ref() {
                    if let Err(error) = active.session.skip().await {
                        tracing::warn!(%error, "skip shortcut failed");
                    }
                }
            });
        }
        ShortcutAction::ShowSession => {
            tauri::async_runtime::spawn(async move {
                let (active, stopped) =
                    crate::commands::session::stop_active_session_with_outcome(&app).await;
                handle_home(active, async move { stopped }, || {
                    app.state::<crate::MainWindowController>()
                        .show_at("/session")
                })
                .await;
            });
        }
        ShortcutAction::ToggleOverlay => {
            let Some(overlay) = app
                .try_state::<Overlay>()
                .map(|state| state.inner().clone())
            else {
                report_unavailable(&app);
                return;
            };
            tauri::async_runtime::spawn(async move {
                // `gr-overlay` retains and publishes a structured failure;
                // this log is only a trace line, never the user-facing result.
                if let Err(error) = overlay.toggle().await {
                    tracing::warn!(%error, "overlay shortcut failed");
                }
            });
        }
        ShortcutAction::VolumeUp => spawn_volume_nudge(app, 5),
        ShortcutAction::VolumeDown => spawn_volume_nudge(app, -5),
        ShortcutAction::SpeedUp => spawn_speed_nudge(app, 1),
        ShortcutAction::SpeedDown => spawn_speed_nudge(app, -1),
        ShortcutAction::ToggleRoiEditMode => {
            let Some(overlay) = app
                .try_state::<Overlay>()
                .map(|state| state.inner().clone())
            else {
                report_unavailable(&app);
                return;
            };
            tauri::async_runtime::spawn(async move {
                match overlay.toggle_roi_edit_mode().await {
                    Ok(true) => tracing::info!("roi edit mode entered"),
                    Ok(false) => tracing::info!("roi edit mode left (or ignored)"),
                    Err(error) => tracing::warn!(%error, "roi edit mode shortcut failed"),
                }
            });
        }
    }
}

async fn handle_home(
    active: bool,
    stop: impl std::future::Future<Output = Result<(), String>>,
    show_setup: impl FnOnce(),
) {
    if active {
        if let Err(error) = stop.await {
            tracing::warn!(%error, "session shortcut stop failed");
        }
    }
    show_setup();
}

/// Retains why the shortcut could not reach an overlay at all.
///
/// This is the path that previously produced only a log line when the
/// capability report was true but no `Overlay` managed state existed. The
/// frontend sees the same status snapshot and event as a presenter failure.
fn report_unavailable<R: tauri::Runtime>(app: &AppHandle<R>) {
    let capabilities = gr_os::platform_capabilities();
    let reason = capabilities
        .external_overlay_reason
        .unwrap_or_else(|| "the external overlay is not available in this session".to_owned());
    if let Some(status) = app.try_state::<Arc<OverlayStatusStore<R>>>() {
        status.unavailable(reason.clone());
    }
    tracing::warn!(
        reason,
        "overlay shortcut ignored because overlay state is unavailable"
    );
}

fn spawn_volume_nudge(app: AppHandle, delta: i16) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::volume::nudge(app, delta).await {
            tracing::warn!(%error, delta, "volume shortcut failed");
        }
    });
}

fn spawn_speed_nudge(app: AppHandle, delta: i16) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::speed::nudge(app, delta).await {
            tracing::warn!(%error, delta, "speed shortcut failed");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{handle_home, report_unavailable, OverlayStatusStore};
    use gr_core::{OverlayOperationalStatus, OverlayRuntimeState};
    use std::cell::RefCell;
    use std::sync::Arc;
    use tauri::Manager;

    #[test]
    fn home_stops_active_session_before_showing_setup() {
        let calls = RefCell::new(Vec::new());
        tauri::async_runtime::block_on(handle_home(
            true,
            async {
                calls.borrow_mut().push("stop");
                Ok(())
            },
            || calls.borrow_mut().push("show setup"),
        ));
        assert_eq!(*calls.borrow(), ["stop", "show setup"]);
    }

    #[test]
    fn home_without_session_only_shows_setup() {
        let calls = RefCell::new(Vec::new());
        tauri::async_runtime::block_on(handle_home(
            false,
            async {
                calls.borrow_mut().push("stop");
                Ok(())
            },
            || calls.borrow_mut().push("show setup"),
        ));
        assert_eq!(*calls.borrow(), ["show setup"]);
    }

    #[test]
    fn an_unmanaged_overlay_shortcut_retains_the_capability_reason() {
        let app = tauri::test::mock_app();
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![
                crate::overlay_status::OverlayStatusChanged
            ])
            .mount_events(&app);
        let store = OverlayStatusStore::new(
            app.handle().clone(),
            OverlayOperationalStatus::new(OverlayRuntimeState::Idle),
        );
        app.manage(Arc::clone(&store));

        report_unavailable(app.handle());

        let status = store.get();
        assert_eq!(status.state, OverlayRuntimeState::Unavailable);
        assert!(status.reason.is_some());
    }

    #[test]
    fn home_restores_window_even_when_stop_fails() {
        let mut shown = false;
        tauri::async_runtime::block_on(handle_home(
            true,
            async { Err("stop failed".to_owned()) },
            || shown = true,
        ));
        assert!(shown);
    }
}
