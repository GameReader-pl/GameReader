use std::sync::Arc;

use gr_core::{OverlayError, OverlayOperationalStatus, OverlayRecoveryAction};
use gr_overlay::Overlay;
use tauri::{AppHandle, Manager, State};

use crate::overlay_status::OverlayStatusStore;

/// Returns the retained operational overlay status.
///
/// This is the rehydration path after the main window was destroyed during a
/// session or after an overlay failure happened while no webview existed.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
pub fn get_overlay_status(state: State<'_, Arc<OverlayStatusStore>>) -> OverlayOperationalStatus {
    state.get()
}

/// Toggles the external overlay for the active session.
///
/// The returned error is still useful to a direct caller, but the shortcut
/// path (`Alt+D` by default) does not invoke this command. Every failure is
/// therefore also retained in `OverlayStatusStore` and emitted through
/// `overlay-status-changed`, including a missing managed overlay and geometry
/// rejection of a window/virtual portal source.
///
/// # Errors
///
/// Returns a descriptive error when the overlay is unavailable on this
/// session or the presenter rejects the toggle.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub async fn toggle_overlay(app: AppHandle) -> Result<bool, String> {
    let Some(overlay) = app.try_state::<Overlay>() else {
        let capabilities = gr_os::platform_capabilities();
        let reason = capabilities
            .external_overlay_reason
            .unwrap_or_else(|| "the external overlay is not available on this platform".to_owned());
        if let Some(status) = app.try_state::<Arc<OverlayStatusStore>>() {
            status.unavailable(reason.clone());
        }
        return Err(reason);
    };
    let result = overlay.inner().clone().toggle().await;
    if let Err(error) = &result {
        if let Some(status) = app.try_state::<Arc<OverlayStatusStore>>() {
            status.failed(error.to_string(), recovery_for(error));
        }
    }
    result.map_err(|error| error.to_string())
}

fn recovery_for(error: &OverlayError) -> OverlayRecoveryAction {
    match error {
        OverlayError::Geometry(_) => OverlayRecoveryAction::SelectMonitorSource,
        OverlayError::Presenter(_) => OverlayRecoveryAction::Retry,
    }
}
