use std::sync::Arc;

use gr_core::{CaptureTarget, OverlayError, PixelRect, TargetGeometry};

#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Clone)]
struct UnsupportedGeometry {
    reason: String,
}

impl TargetGeometry for UnsupportedGeometry {
    fn screen_rect(&self, _target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
        Err(OverlayError::Geometry(self.reason.clone()))
    }
}

/// Builds the target-geometry adapter used by the overlay orchestrator.
///
/// Windows uses live Win32 screen geometry. Linux uses the live portal
/// session's compositor-space rectangle when a real overlay transport exists
/// (native X11 or XWayland); the same check gates
/// `external_overlay_supported`, so this is a safety net for a caller that
/// ignores the capability.
#[must_use]
pub fn target_geometry() -> Arc<dyn TargetGeometry> {
    #[cfg(windows)]
    {
        Arc::new(gr_os_windows::WindowsTargetGeometry)
    }
    #[cfg(target_os = "linux")]
    {
        match gr_os_linux::overlay_transport() {
            Ok(_) => Arc::new(gr_os_linux::LinuxTargetGeometry),
            Err(reason) => Arc::new(UnsupportedGeometry { reason }),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(UnsupportedGeometry {
            reason: "the external overlay is not available on this platform".to_owned(),
        })
    }
}

/// Whether the Linux overlay presenter must force winit's X11 backend.
///
/// On a Wayland session the overlay runs on XWayland, while winit's default
/// choice with both `WAYLAND_DISPLAY` and `DISPLAY` present is Wayland. The
/// production composition root passes this through to
/// `EguiOverlayPresenter::new_with_xwayland`; on every other platform it is
/// `false` and the presenter's default backend is unchanged.
#[must_use]
pub fn overlay_requires_xwayland() -> bool {
    #[cfg(target_os = "linux")]
    {
        matches!(
            gr_os_linux::overlay_transport(),
            Ok(gr_os_linux::OverlayTransport::WaylandX11)
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}
