//! Capability report for the Windows adapter.

use gr_core::PlatformCapabilities;

/// Capabilities implemented by this crate on Windows. The values are static
/// because every listed subsystem is compiled in and wired by the composition
/// root; an individual probe failure is reported by that subsystem, not here.
#[must_use]
pub fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        hooks_supported: true,
        portal_capture_supported: false,
        capture_devices_supported: true,
        audio_ducking_supported: true,
        external_overlay_supported: true,
        external_overlay_reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_every_windows_subsystem() {
        let capabilities = capabilities();
        assert!(capabilities.hooks_supported);
        assert!(!capabilities.portal_capture_supported);
        assert!(capabilities.capture_devices_supported);
        assert!(capabilities.audio_ducking_supported);
        assert!(capabilities.external_overlay_supported);
    }
}
