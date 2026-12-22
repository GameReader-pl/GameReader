use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use super::command;
use crate::MainWindowController;

const TRAY_ID: &str = "main-tray";

/// The "Zatrzymaj sesję" entry, kept as Tauri-managed state so its enabled
/// state can be flipped in place instead of rebuilding + swapping the menu.
pub struct StopSessionItem(MenuItem<Wry>);

/// Creates the system-tray icon with a native Win32 context menu attached. The
/// menu is built once here; only item state changes afterwards.
pub fn setup_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("default window icon not available")?;

    let item = |(id, label): (&str, &str), enabled: bool| {
        MenuItem::with_id(app, id, label, enabled, None::<&str>)
    };
    let show_main = item(command::SHOW_MAIN, true)?;
    let hide_main = item(command::HIDE_MAIN, true)?;
    let settings = item(command::SETTINGS, true)?;
    let stop_session = item(command::STOP_SESSION, false)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = item(command::QUIT, true)?;
    let menu = Menu::with_items(
        app,
        &[
            &show_main,
            &hide_main,
            &settings,
            &stop_session,
            &separator,
            &quit,
        ],
    )?;
    app.manage(StopSessionItem(stop_session));

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(command::TITLE)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| command::run(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            let controller = tray.app_handle().state::<MainWindowController>();
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => controller.toggle(),
                TrayIconEvent::DoubleClick { .. } => controller.show(),
                // Right-click pops the native context menu automatically.
                _ => {}
            }
        })
        .build(app)?;

    Ok(())
}

/// Enables the "Zatrzymaj sesję" item only while a session is running.
pub fn set_menu_session_active(app: &AppHandle, active: bool) {
    let Some(item) = app.try_state::<StopSessionItem>() else {
        return;
    };
    if let Err(error) = item.0.set_enabled(active) {
        tracing::warn!(%error, "failed to update tray stop-session item");
    }
}

/// Updates the tray tooltip to reflect a running session's voice pack name.
pub fn set_session_label(app: &AppHandle, label: Option<&str>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let _ = tray.set_tooltip(Some(command::tooltip(label)));
}
