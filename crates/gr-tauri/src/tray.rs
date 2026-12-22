//! System tray: Tauri's tray on Windows, a StatusNotifierItem on Linux (see
//! the `tauri` dependency in `Cargo.toml` for why Linux differs). Both show the
//! same menu and run the same commands.

mod command;
#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(target_os = "linux")]
mod status_notifier;

#[cfg(not(target_os = "linux"))]
pub use native::{set_menu_session_active, set_session_label, setup_tray};
#[cfg(target_os = "linux")]
pub use status_notifier::{set_menu_session_active, set_session_label, setup_tray};
