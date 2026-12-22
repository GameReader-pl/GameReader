//! Capability report for the Linux adapter.

use gr_core::PlatformCapabilities;

use crate::session;

/// What the Linux adapter implements.
///
/// Portal ScreenCast capture is the only supported capture source. The
/// external overlay is an X11 override-redirect window: a native X11 session
/// needs a compositing manager for per-pixel transparency, while Wayland uses
/// the same presenter through XWayland when that display is actually
/// reachable. The reason string is surfaced to the UI so an unavailable
/// overlay is never a silent absence. This is a session capability, not a
/// promise that a particular portal source has placeable geometry.
#[must_use]
pub fn capabilities() -> PlatformCapabilities {
    let overlay = if cfg!(target_os = "linux") {
        session::overlay_support()
    } else {
        Err("the external overlay is only implemented on Linux X11".to_owned())
    };
    PlatformCapabilities {
        hooks_supported: false,
        portal_capture_supported: cfg!(target_os = "linux"),
        capture_devices_supported: false,
        audio_ducking_supported: false,
        external_overlay_supported: overlay.is_ok(),
        external_overlay_reason: overlay.err(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_only_portal_capture_and_session_appropriate_overlay() {
        let capabilities = capabilities();
        assert_eq!(
            capabilities.portal_capture_supported,
            cfg!(target_os = "linux")
        );
        assert!(!capabilities.hooks_supported);
        assert!(!capabilities.capture_devices_supported);
        assert!(!capabilities.audio_ducking_supported);
        assert_eq!(
            capabilities.external_overlay_supported,
            capabilities.external_overlay_reason.is_none()
        );
        if !capabilities.external_overlay_supported {
            assert!(capabilities.external_overlay_reason.is_some());
        }
    }
}
