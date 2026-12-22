use gr_core::{CaptureTarget, OverlayError, PixelRect, TargetGeometry};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsTargetGeometry;

impl TargetGeometry for WindowsTargetGeometry {
    fn screen_rect(&self, _target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
        Err(OverlayError::Geometry(
            "target geometry is unavailable on this platform".to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_unavailable_geometry() {
        assert!(matches!(
            WindowsTargetGeometry.screen_rect(&CaptureTarget::Primary),
            Err(OverlayError::Geometry(message))
                if message == "target geometry is unavailable on this platform"
        ));
    }
}
