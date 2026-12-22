//! What the tray menu says and what its entries do, shared by both backends.

use tauri::{AppHandle, Manager};

use crate::MainWindowController;

pub(super) const SHOW_MAIN: (&str, &str) = ("show_main", "Pokaż okno");
pub(super) const HIDE_MAIN: (&str, &str) = ("hide_main", "Ukryj okno");
pub(super) const SETTINGS: (&str, &str) = ("settings", "Ustawienia…");
pub(super) const STOP_SESSION: (&str, &str) = ("stop_session", "Zatrzymaj sesję");
pub(super) const QUIT: (&str, &str) = ("quit", "Wyłącz GameReader");
pub(super) const TITLE: &str = "GameReader 2.0";
/// Frontend route the "Ustawienia…" entry opens (`ROUTES.settingsSystem`).
const SETTINGS_ROUTE: &str = "/settings/system";

/// Tooltip for the idle tray, or for a running session's voice pack.
pub(super) fn tooltip(session_label: Option<&str>) -> String {
    match session_label {
        Some(label) => format!("{TITLE}\nAktywna gra: {label}"),
        None => TITLE.to_owned(),
    }
}

/// Runs the menu entry with `id`. Call on the main thread.
pub(super) fn run(app: &AppHandle, id: &str) {
    // `MainWindowController` is managed before `setup_tray` runs, so the
    // lookup cannot fail once these callbacks are reachable.
    let controller = || app.state::<MainWindowController>();
    if id == SHOW_MAIN.0 {
        controller().show();
    } else if id == HIDE_MAIN.0 {
        controller().dismiss();
    } else if id == SETTINGS.0 {
        controller().show_at(SETTINGS_ROUTE);
    } else if id == STOP_SESSION.0 {
        // Same teardown the `stop_session` command runs — models, pack cache,
        // and overlay are all released here too.
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = crate::commands::session::stop_active_session(&app).await {
                tracing::warn!(%error, "tray stop session failed");
            }
        });
    } else if id == QUIT.0 {
        // `exit` reports a `Some(code)` on `RunEvent::ExitRequested`, which
        // `lib.rs` treats as an explicit quit and lets through.
        app.exit(0);
    }
}
