use std::sync::{Arc, RwLock};

use gr_core::{OverlayOperationalStatus, OverlayRecoveryAction, OverlayStatusSink};
use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;
use tracing::warn;

/// Event emitted whenever the external overlay's operational status changes.
///
/// The payload is the complete current status, not a diff, so a main window
/// recreated after a session (or after the shortcut failed while it was
/// destroyed) can render the retained failure immediately.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct OverlayStatusChanged(pub OverlayOperationalStatus);

/// Process-wide operational overlay status shared by the shortcut dispatch,
/// presenter failure callback, and the session lifecycle.
#[derive(Debug)]
pub struct OverlayStatusStore<R: tauri::Runtime = tauri::Wry> {
    app: AppHandle<R>,
    status: RwLock<OverlayOperationalStatus>,
}

impl<R: tauri::Runtime> OverlayStatusStore<R> {
    /// Creates the store with the state known before any session starts.
    #[must_use]
    pub fn new(app: AppHandle<R>, initial: OverlayOperationalStatus) -> Arc<Self> {
        Arc::new(Self {
            app,
            status: RwLock::new(initial),
        })
    }

    /// Returns the retained snapshot for `get_overlay_status`.
    #[must_use]
    pub fn get(&self) -> OverlayOperationalStatus {
        self.status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Stores and emits a new status unless it is identical to the retained
    /// one. Identical render failures can occur every frame; re-emitting them
    /// would flood the frontend without changing what it renders.
    pub fn set(&self, status: OverlayOperationalStatus) {
        let mut current = self
            .status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *current == status {
            return;
        }
        *current = status.clone();
        drop(current);
        if let Err(error) = OverlayStatusChanged(status).emit(&self.app) {
            warn!(%error, "failed to emit overlay status event");
        }
    }

    /// Marks the overlay unavailable for this session with a capability reason.
    pub fn unavailable(&self, reason: impl Into<String>) {
        self.set(OverlayOperationalStatus::unavailable(reason));
    }

    /// Records a failure that happened outside `gr-overlay` (for example a
    /// missing managed state) and keeps the recovery action explicit.
    pub fn failed(&self, reason: impl Into<String>, recovery: OverlayRecoveryAction) {
        self.set(OverlayOperationalStatus::failed(reason, recovery));
    }
}

impl<R: tauri::Runtime> OverlayStatusSink for OverlayStatusStore<R> {
    fn publish(&self, status: OverlayOperationalStatus) {
        self.set(status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::OverlayRuntimeState;

    fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
        let app = tauri::test::mock_app();
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![OverlayStatusChanged])
            .mount_events(&app);
        app
    }

    #[test]
    fn unavailable_reason_survives_as_the_queryable_snapshot() {
        let app = mock_app();
        let store = OverlayStatusStore::new(
            app.handle().clone(),
            OverlayOperationalStatus::new(OverlayRuntimeState::Idle),
        );
        store.unavailable("this Wayland session has no reachable XWayland display");

        let status = store.get();
        assert_eq!(status.state, OverlayRuntimeState::Unavailable);
        assert!(status
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("XWayland")));
        assert_eq!(status.recovery, None);
    }

    #[test]
    fn failed_reason_carries_the_recovery_action_for_a_recreated_window() {
        let app = mock_app();
        let store = OverlayStatusStore::new(
            app.handle().clone(),
            OverlayOperationalStatus::new(OverlayRuntimeState::Idle),
        );
        store.failed(
            "a window portal source has no global position",
            OverlayRecoveryAction::SelectMonitorSource,
        );

        let status = store.get();
        assert_eq!(status.state, OverlayRuntimeState::Failed);
        assert_eq!(
            status.recovery,
            Some(OverlayRecoveryAction::SelectMonitorSource)
        );
        assert!(status
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("window portal source")));
    }
}
