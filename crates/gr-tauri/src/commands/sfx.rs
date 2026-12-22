use tauri::AppHandle;

/// Plays `<resources>/sfx/<name>.opus` once on a dedicated audio thread, fully
/// separate from the session's subtitle engine. Fire-and-forget: missing asset
/// or folder is silently ignored, and a wedged device never blocks the caller.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub fn play_sfx(app: AppHandle, name: String) {
    crate::sfx::play_by_name(&app, &name, 0.7);
}
