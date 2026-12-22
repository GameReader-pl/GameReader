//! External-overlay geometry for Linux portal sources.
//!
//! The overlay is only constructed when [`crate::session::overlay_support`]
//! succeeds (X11 with a compositing manager, or XWayland). Placement still
//! comes from the live portal session: the ScreenCast portal is the only
//! component that knows where the user's chosen source actually is, and the
//! window manager does not reveal another application's global rectangle to
//! us.
//!
//! `Start` reports compositor coordinates, not X11 pixels. [`mapping`] proves
//! the mapping against the live RandR layout before this adapter hands a
//! rectangle to the presenter; an unprovable scaled/mixed layout is refused
//! with an operational reason instead of placing the overlay by guesswork.

mod mapping;
mod x11;

use gr_core::{CaptureTarget, OverlayError, PixelRect, TargetGeometry};

use crate::portal;

/// Resolves the live portal source to its X11-space rectangle.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxTargetGeometry;

impl TargetGeometry for LinuxTargetGeometry {
    fn screen_rect(&self, target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
        match target {
            CaptureTarget::Portal { id, name } => {
                let compositor = portal::overlay_rect(id).map_err(|reason| {
                    OverlayError::Geometry(format!("portal source \"{name}\": {reason}"))
                })?;
                let monitors = x11::monitors().map_err(|reason| {
                    OverlayError::Geometry(format!(
                        "portal source \"{name}\": the overlay cannot resolve the X11 monitor layout: {reason}"
                    ))
                })?;
                mapping::portal_to_x11(compositor, &monitors).map_err(|reason| {
                    OverlayError::Geometry(format!("portal source \"{name}\": {reason}"))
                })
            }
            other => Err(OverlayError::Geometry(format!(
                "the Linux external overlay only supports portal capture sources, not {other:?}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_portal_targets_report_a_precise_reason() {
        let error = LinuxTargetGeometry
            .screen_rect(&CaptureTarget::Monitor { id: 1 })
            .unwrap_err();
        let OverlayError::Geometry(reason) = error else {
            panic!("expected geometry error");
        };
        assert!(reason.contains("only supports portal"));
    }

    #[test]
    fn a_stale_portal_handle_reports_the_registry_reason() {
        let error = LinuxTargetGeometry
            .screen_rect(&CaptureTarget::Portal {
                id: "missing".to_owned(),
                name: "Monitor".to_owned(),
            })
            .unwrap_err();
        let OverlayError::Geometry(reason) = error else {
            panic!("expected geometry error");
        };
        assert!(reason.contains("no longer selected"), "{reason}");
    }
}
