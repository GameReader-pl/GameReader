use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

/// Emitted after the set of installed voice packs changed (install, update,
/// uninstall, ZIP import or removal), whichever view started it. Views that
/// list installed packs reload on it instead of relying on the mutation having
/// been started from their own page.
#[derive(Debug, Clone, Copy, Serialize, Type, Event)]
pub struct LibraryChanged;

/// Notifies every webview that the installed-pack set changed. Delivery is
/// best-effort: a missing window only means nobody is listening.
pub(crate) fn emit_library_changed(app: &AppHandle) {
    if let Err(error) = LibraryChanged.emit(app) {
        tracing::warn!(%error, "failed to emit library-changed event");
    }
}
