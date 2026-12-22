//! Platform capability reporting. The frontend uses this instead of sniffing
//! the operating system; unsupported actions are hidden or disabled from the
//! first render, including direct command calls that bypass the UI.

use gr_core::PlatformCapabilities;

/// Capabilities of the running platform adapter.
#[tauri::command]
#[specta::specta]
#[tracing::instrument]
pub fn get_platform_capabilities() -> PlatformCapabilities {
    gr_os::platform_capabilities()
}
