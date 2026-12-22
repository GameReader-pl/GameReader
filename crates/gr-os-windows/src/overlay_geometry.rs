use gr_core::{CaptureTarget, OverlayError, PixelRect, TargetGeometry};

use crate::gpu_capture::geometry::{resolve_monitor, window_rect};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsTargetGeometry;

impl TargetGeometry for WindowsTargetGeometry {
    fn screen_rect(&self, target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
        match target {
            CaptureTarget::Primary => monitor_rect(None),
            CaptureTarget::Monitor { id } => monitor_rect(Some(*id)),
            CaptureTarget::Window { hwnd, .. } => {
                let rect = window_rect(*hwnd).map_err(OverlayError::Geometry)?;
                Ok(rect_from_edges(
                    rect.left,
                    rect.top,
                    rect.right,
                    rect.bottom,
                ))
            }
            // The picture comes from another machine or a console, so there is
            // nothing on this desktop to draw the overlay over.
            CaptureTarget::Device { name, .. } => Err(OverlayError::Geometry(format!(
                "capture device \"{name}\" has no position on this screen"
            ))),
            CaptureTarget::Portal { name, .. } => Err(OverlayError::Geometry(format!(
                "portal source \"{name}\" has no position on this screen"
            ))),
        }
    }
}

fn monitor_rect(id: Option<u32>) -> Result<PixelRect, OverlayError> {
    let monitor = resolve_monitor(id).map_err(OverlayError::Geometry)?;
    Ok(PixelRect {
        x: monitor.left,
        y: monitor.top,
        width: monitor.width,
        height: monitor.height,
    })
}

fn rect_from_edges(left: i32, top: i32, right: i32, bottom: i32) -> PixelRect {
    PixelRect {
        x: left,
        y: top,
        width: extent(left, right),
        height: extent(top, bottom),
    }
}

fn extent(start: i32, end: i32) -> u32 {
    i64::from(end)
        .saturating_sub(i64::from(start))
        .clamp(1, i64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_from_edges_preserves_virtual_desktop_coordinates() {
        assert_eq!(
            rect_from_edges(-1920, -40, 0, 1040),
            PixelRect {
                x: -1920,
                y: -40,
                width: 1920,
                height: 1080,
            }
        );
    }

    #[test]
    fn rect_from_edges_floors_invalid_extents() {
        assert_eq!(rect_from_edges(10, 20, 5, 15).width, 1);
        assert_eq!(rect_from_edges(10, 20, 5, 15).height, 1);
    }
}
