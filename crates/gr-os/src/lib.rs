//! OS facade for GameReader.
//!
//! Everything platform-specific that `gr-tauri` composes passes through this
//! crate: capabilities, screen/window/device discovery, the `ScreenCapture`
//! adapter, audio ducking, packaged-storage detection, overlay geometry and
//! shortcut transport selection. Target `cfg` selection lives here and in the
//! adapter crates, never in Tauri command bodies. Windows delegates to
//! `gr-os-windows`; Linux delegates to `gr-os-linux`; other targets get
//! explicit unsupported stubs.

mod capabilities;
mod capture;
mod ducking;
mod foreground_scope;
mod overlay;
mod portal;
mod shortcuts;
mod storage;
mod store_updates;

pub use capabilities::platform_capabilities;
pub use capture::{
    capture_thumbnails, list_capture_devices, list_monitors, list_windows, process_id_for_window,
    screen_capture, target_info,
};
pub use ducking::{new_audio_ducking, recover_ducked_volumes};
pub use foreground_scope::ForegroundScope;
pub use overlay::{overlay_requires_xwayland, target_geometry};
pub use portal::{
    close_portal_capture_target, release_portal_capture_target, select_portal_capture_target,
};
pub use shortcuts::{shortcut_backend, PortalShortcuts, ShortcutBackend};
pub use storage::packaged_storage_root;
pub use store_updates::store_update_source;

/// The Linux tray. Other platforms use Tauri's own tray.
#[cfg(target_os = "linux")]
pub use gr_os_linux::{LinuxTray, TrayEntry, TrayEvent, TrayImage, TraySpec};
