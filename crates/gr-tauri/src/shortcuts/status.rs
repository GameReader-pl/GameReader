use std::sync::{Arc, RwLock};

use gr_core::ShortcutStatus;
use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;
use tracing::warn;

/// Event emitted whenever shortcut registration status changes.
///
/// The payload is the complete current status, not a diff, so a freshly
/// mounted frontend can render it directly.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct ShortcutsStatusChanged(pub ShortcutStatus);

/// Process-wide shortcut status shared by the native and portal backends.
#[derive(Debug)]
pub struct ShortcutStatusStore {
    app: AppHandle,
    status: RwLock<ShortcutStatus>,
}

impl ShortcutStatusStore {
    #[must_use]
    pub fn new(app: AppHandle, initial: ShortcutStatus) -> Arc<Self> {
        Arc::new(Self {
            app,
            status: RwLock::new(initial),
        })
    }

    /// Returns a snapshot for `get_shortcut_status`.
    #[must_use]
    pub fn get(&self) -> ShortcutStatus {
        self.status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Stores and emits a new status.
    pub fn set(&self, status: ShortcutStatus) {
        *self
            .status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status.clone();
        if let Err(error) = ShortcutsStatusChanged(status).emit(&self.app) {
            warn!(%error, "failed to emit shortcut status event");
        }
    }
}
