//! System tray over the freedesktop StatusNotifierItem protocol.
//!
//! Pure Rust (`ksni` over D-Bus). It replaces `libayatana-appindicator`, which
//! pulls in the GPL-3.0-only `libayatana-indicator`.

mod handle;
mod item;
mod spec;

pub use handle::LinuxTray;
pub use spec::{TrayEntry, TrayEvent, TrayImage, TraySpec};
