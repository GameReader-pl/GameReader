//! Global shortcut runtime status and recovery commands.

use std::sync::Arc;

use gr_core::ShortcutStatus;
use gr_db::Database;
use tauri::{AppHandle, State};

use crate::error::command_error;
use crate::shortcuts::ShortcutStatusStore;

/// Returns the current registration result for every configured shortcut.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
pub fn get_shortcut_status(state: State<'_, Arc<ShortcutStatusStore>>) -> ShortcutStatus {
    state.get()
}

/// Re-reads the persisted bindings and attempts registration again.
///
/// This is the recovery path after the desktop portal disappears, the user
/// dismisses the portal dialog, or every accelerator was taken at startup.
/// Registration is asynchronous on the portal backend; the frontend observes
/// the resulting `pending`/`active`/`failed` state through
/// `get_shortcut_status` and `shortcuts-status-changed`.
///
/// # Errors
///
/// Returns a database error when the saved binding list cannot be loaded.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, state))]
pub async fn retry_shortcut_registration(
    app: AppHandle,
    state: State<'_, Database>,
) -> Result<(), String> {
    let settings = state
        .settings()
        .load_shortcuts()
        .await
        .map_err(command_error)?;
    crate::shortcuts::reregister(&app, &settings);
    tracing::info!(
        bindings = settings.bindings.len(),
        "shortcut registration retried"
    );
    Ok(())
}
