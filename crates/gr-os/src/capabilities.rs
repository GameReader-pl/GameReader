use gr_core::PlatformCapabilities;

/// Capabilities of the adapter selected for the running target.
#[must_use]
pub fn platform_capabilities() -> PlatformCapabilities {
    #[cfg(windows)]
    {
        gr_os_windows::capabilities()
    }
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::capabilities()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        PlatformCapabilities {
            hooks_supported: false,
            portal_capture_supported: false,
            capture_devices_supported: false,
            audio_ducking_supported: false,
            external_overlay_supported: false,
            external_overlay_reason: Some(
                "the external overlay is not implemented on this platform".to_owned(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_claims_only_the_portal_path_and_a_truthful_overlay_state() {
        let capabilities = platform_capabilities();
        if cfg!(target_os = "linux") {
            assert!(capabilities.portal_capture_supported);
            assert!(!capabilities.hooks_supported);
            assert!(!capabilities.capture_devices_supported);
            assert!(!capabilities.audio_ducking_supported);
            // X11 + compositor may claim the overlay; Wayland must explain
            // why it cannot. Never a bare `false` without a reason.
            assert_eq!(
                capabilities.external_overlay_supported,
                capabilities.external_overlay_reason.is_none()
            );
            if !capabilities.external_overlay_supported {
                assert!(capabilities.external_overlay_reason.is_some());
            }
        }
    }

    #[test]
    fn windows_claims_hooks_and_never_the_portal() {
        let capabilities = platform_capabilities();
        if cfg!(windows) {
            assert!(capabilities.hooks_supported);
            assert!(!capabilities.portal_capture_supported);
            assert!(capabilities.capture_devices_supported);
            assert!(capabilities.audio_ducking_supported);
            assert!(capabilities.external_overlay_supported);
        }
    }
}
