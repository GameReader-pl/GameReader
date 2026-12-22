//! Linux-specific OS integrations.
//!
//! The supported transport is an XDG desktop-portal ScreenCast session over
//! PipeWire: the user explicitly selects a monitor or window, and the same
//! authorized stream serves preview, target geometry, ROI capture and live
//! OCR sessions. There is no direct X11 fallback and no screenshot polling.
//!
//! Audio ducking is a documented no-op on Linux (the UI hides it via
//! [`gr_core::PlatformCapabilities`]). Global shortcuts use the existing X11
//! key-grab path on an X11 session and the XDG GlobalShortcuts portal on
//! Wayland. The external overlay is an X11 override-redirect window: a native
//! X11 session uses it directly, and a Wayland session uses it through
//! XWayland when that display is actually reachable (Flatpak needs
//! `--socket=x11`; `fallback-x11` is withheld when Wayland is available).
//! Neither path guesses from `DISPLAY`. The crate compiles to a small
//! unsupported stub on other targets so the workspace still builds everywhere.

mod capabilities;
#[cfg(target_os = "linux")]
mod capture;
#[cfg(target_os = "linux")]
mod frame;
#[cfg(target_os = "linux")]
mod overlay_geometry;
#[cfg(target_os = "linux")]
mod portal;
mod session;
#[cfg(target_os = "linux")]
mod shortcuts;
#[cfg(target_os = "linux")]
mod tray;

#[cfg(not(target_os = "linux"))]
mod capture_fallback;

pub use capabilities::capabilities;
#[cfg(target_os = "linux")]
pub use capture::{capture_thumbnails, LinuxCapture, MAX_THUMB_WIDTH};
#[cfg(not(target_os = "linux"))]
pub use capture_fallback::{capture_thumbnails, LinuxCapture, MAX_THUMB_WIDTH};
#[cfg(target_os = "linux")]
pub use overlay_geometry::LinuxTargetGeometry;
pub use session::{
    graphical_session, overlay_support, overlay_transport, shortcut_transport,
    x11_compositor_available, x11_display_reachable, GraphicalSession, OverlayTransport,
    ShortcutTransport,
};
#[cfg(target_os = "linux")]
pub use shortcuts::PortalShortcuts;
#[cfg(target_os = "linux")]
pub use tray::{LinuxTray, TrayEntry, TrayEvent, TrayImage, TraySpec};

#[cfg(target_os = "linux")]
pub use portal::{
    close as close_portal_target, release as release_portal_target, select as select_portal_target,
};
