use gr_os::{LinuxTray, TrayEntry, TrayEvent, TrayImage, TraySpec};
use tauri::{AppHandle, Manager};

use super::command;
use crate::MainWindowController;

/// Publishes the tray item. It lives as managed state for the app's lifetime.
pub fn setup_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let icon = app
        .default_window_icon()
        .ok_or("default window icon not available")?;
    let action = |(id, label): (&'static str, &'static str), enabled: bool| TrayEntry::Action {
        id,
        label,
        enabled,
    };
    let spec = TraySpec {
        id: app.config().identifier.clone(),
        title: command::TITLE.to_owned(),
        icon: TrayImage {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.rgba().to_vec(),
        },
        entries: vec![
            action(command::SHOW_MAIN, true),
            action(command::HIDE_MAIN, true),
            action(command::SETTINGS, true),
            action(command::STOP_SESSION, false),
            TrayEntry::Separator,
            action(command::QUIT, true),
        ],
    };

    let handle = app.handle().clone();
    let tray = LinuxTray::spawn(spec, move |event| {
        // The callback runs on the tray's thread, which must not be blocked.
        let app = handle.clone();
        if let Err(error) = handle.run_on_main_thread(move || dispatch(&app, event)) {
            tracing::warn!(%error, "failed to handle a tray event");
        }
    })?;
    app.manage(tray);
    Ok(())
}

fn dispatch(app: &AppHandle, event: TrayEvent) {
    match event {
        TrayEvent::Activated => app.state::<MainWindowController>().toggle(),
        TrayEvent::Action(id) => command::run(app, id),
    }
}

/// Enables the "Zatrzymaj sesję" item only while a session is running.
pub fn set_menu_session_active(app: &AppHandle, active: bool) {
    if let Some(tray) = app.try_state::<LinuxTray>() {
        tray.set_enabled(command::STOP_SESSION.0, active);
    }
}

/// Updates the tray tooltip to reflect a running session's voice pack name.
pub fn set_session_label(app: &AppHandle, label: Option<&str>) {
    if let Some(tray) = app.try_state::<LinuxTray>() {
        tray.set_tooltip(command::tooltip(label));
    }
}
