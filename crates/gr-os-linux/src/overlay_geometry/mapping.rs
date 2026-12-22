//! Trustworthy compositor → X11 coordinate mapping.
//!
//! The ScreenCast portal reports `position`/`size` in **compositor
//! coordinates**, which are not necessarily pixels: a compositor may scale a
//! logical monitor layout before applying it to the stream. The overlay window
//! is an X11 surface, so those values cannot be used verbatim as
//! `PhysicalPosition`/`PhysicalSize`.
//!
//! The only mapping that is provable without guessing is an exact match
//! against one RandR monitor in the X11 root coordinate space. A single-monitor
//! layout additionally permits an exact integer scale (`1×`, `2×`, …): with one
//! output there is no ambiguity about which monitor the portal selected. Mixed
//! or fractional layouts are refused with an actionable reason rather than
//! misplaced.

use gr_core::PixelRect;

/// One monitor as reported by RandR, in X11 root pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct X11Monitor {
    /// Left edge in the X11 root coordinate space.
    pub(crate) x: i32,
    /// Top edge in the X11 root coordinate space.
    pub(crate) y: i32,
    /// Width in X11 pixels.
    pub(crate) width: u32,
    /// Height in X11 pixels.
    pub(crate) height: u32,
}

impl X11Monitor {
    fn rect(self) -> PixelRect {
        PixelRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Resolves a portal monitor rectangle into the presenter's X11 pixel space.
///
/// Returns the matching X11 rectangle. The portal rectangle is only accepted
/// when the layout proves the mapping; dimensions alone are never treated as
/// sufficient evidence.
pub(crate) fn portal_to_x11(
    portal: PixelRect,
    monitors: &[X11Monitor],
) -> Result<PixelRect, String> {
    let valid: Vec<X11Monitor> = monitors
        .iter()
        .copied()
        .filter(|monitor| monitor.width > 0 && monitor.height > 0)
        .collect();
    if valid.is_empty() {
        return Err(
            "the X11 display did not report any monitor geometry, so the portal source cannot be placed"
                .to_owned(),
        );
    }

    if let Some(exact) = valid.iter().find(|monitor| monitor.rect() == portal) {
        return Ok(exact.rect());
    }

    // A single output makes an integer compositor scale unambiguous: there is
    // only one X11 monitor the source can be. Fractional or mixed layouts are
    // not provable without a monitor identity the portal does not expose.
    if valid.len() == 1 {
        let monitor = valid[0];
        for scale in 2..=4_i64 {
            let scaled = PixelRect {
                x: i32::try_from(i64::from(portal.x) * scale).unwrap_or(i32::MAX),
                y: i32::try_from(i64::from(portal.y) * scale).unwrap_or(i32::MAX),
                width: u32::try_from(i64::from(portal.width) * scale).unwrap_or(u32::MAX),
                height: u32::try_from(i64::from(portal.height) * scale).unwrap_or(u32::MAX),
            };
            if monitor.rect() == scaled {
                tracing::info!(
                    scale,
                    portal_x = portal.x,
                    portal_y = portal.y,
                    x11_x = monitor.x,
                    x11_y = monitor.y,
                    "mapped portal geometry to the single X11 monitor through an integer scale"
                );
                return Ok(monitor.rect());
            }
        }
    }

    let x11_layout = valid
        .iter()
        .map(|monitor| {
            format!(
                "{}x{}+{}+{}",
                monitor.width, monitor.height, monitor.x, monitor.y
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "the desktop portal reports {}x{} at ({}, {}) in compositor coordinates, but no X11 monitor matches that rectangle (X11 layout: {x11_layout}). Scaled or mixed-DPI layouts cannot be mapped into X11 pixels without guessing; choose a monitor source on a single-scale layout or use a native X11 session",
        portal.width, portal.height, portal.x, portal.y
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PixelRect {
        PixelRect {
            x,
            y,
            width,
            height,
        }
    }

    fn monitor(x: i32, y: i32, width: u32, height: u32) -> X11Monitor {
        X11Monitor {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn scale_one_maps_exact_geometry_including_negative_and_nonzero_origins() {
        let monitors = [monitor(-1920, 0, 1920, 1080), monitor(0, 40, 2560, 1440)];
        assert_eq!(
            portal_to_x11(rect(-1920, 0, 1920, 1080), &monitors).unwrap(),
            rect(-1920, 0, 1920, 1080)
        );
        assert_eq!(
            portal_to_x11(rect(0, 40, 2560, 1440), &monitors).unwrap(),
            rect(0, 40, 2560, 1440)
        );
    }

    #[test]
    fn a_single_monitor_scale_two_layout_maps_unambiguously() {
        let monitors = [monitor(0, 0, 2560, 1440)];
        assert_eq!(
            portal_to_x11(rect(0, 0, 1280, 720), &monitors).unwrap(),
            rect(0, 0, 2560, 1440)
        );
    }

    #[test]
    fn a_single_monitor_scale_two_mapping_handles_a_negative_origin() {
        let monitors = [monitor(-3840, 0, 3840, 2160)];
        assert_eq!(
            portal_to_x11(rect(-1920, 0, 1920, 1080), &monitors).unwrap(),
            rect(-3840, 0, 3840, 2160)
        );
    }

    #[test]
    fn mixed_scale_layouts_are_refused_instead_of_guessed() {
        // Portal reports logical rectangles; X11 reports physical ones. No
        // portal rectangle matches an X11 monitor exactly, and there are two
        // outputs, so a uniform scale cannot be proven either.
        let monitors = [monitor(0, 0, 2560, 1440), monitor(2560, 0, 1920, 1080)];
        let error = portal_to_x11(rect(0, 0, 1280, 720), &monitors).unwrap_err();
        assert!(error.contains("mixed-DPI"), "{error}");
        assert!(error.contains("cannot be mapped"), "{error}");
    }

    #[test]
    fn a_union_desktop_rectangle_is_not_accepted_from_dimensions_alone() {
        // A compositor that reports the whole virtual desktop instead of a
        // monitor must not be mistaken for a single X11 monitor just because
        // its origin and dimensions happen to match the root window.
        let monitors = [monitor(0, 0, 1920, 1080), monitor(1920, 0, 1920, 1080)];
        assert!(portal_to_x11(rect(0, 0, 3840, 1080), &monitors).is_err());
    }

    #[test]
    fn stale_geometry_is_refused_after_the_x11_layout_changes() {
        let before = [monitor(0, 0, 1920, 1080)];
        let portal = rect(0, 0, 1920, 1080);
        assert!(portal_to_x11(portal, &before).is_ok());

        // User unplugged the monitor / changed the layout while the portal
        // session stayed alive. The retained Start rectangle must not be used
        // against the new output list.
        let after = [monitor(0, 0, 2560, 1440)];
        assert!(portal_to_x11(portal, &after).is_err());
    }

    #[test]
    fn no_reported_monitors_has_a_precise_reason() {
        let error = portal_to_x11(rect(0, 0, 1920, 1080), &[]).unwrap_err();
        assert!(error.contains("did not report any monitor"), "{error}");
    }
}
