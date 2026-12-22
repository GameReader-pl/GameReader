use gr_core::{AppUpdateStatus, UpdateStatusSink};
use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

/// Emitted whenever the app update status changes. The payload is the complete
/// status, not a diff.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct AppUpdateStatusChanged(pub AppUpdateStatus);

/// Forwards status transitions to the frontend. `gr_update::AppUpdater` retains
/// the snapshot for a window created later.
pub(super) struct UpdateStatusEvents {
    app: AppHandle,
}

impl UpdateStatusEvents {
    pub(super) fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl UpdateStatusSink for UpdateStatusEvents {
    fn publish(&self, status: &AppUpdateStatus) {
        if let Err(error) = AppUpdateStatusChanged(status.clone()).emit(&self.app) {
            tracing::warn!(%error, "failed to emit app update status event");
        }
    }
}
