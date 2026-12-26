use std::sync::Arc;

use gr_core::{CaptureTarget, CaptureTargetInfo, RoiSpec};
use image::DynamicImage;

use crate::sdr_colors::SdrColors;
use crate::types::OcrError;

pub trait ScreenCapture: Send + Sync + std::fmt::Debug {
    /// Optionally create a handle scoped to one live OCR task. The task and
    /// its outstanding blocking read share ownership, including on cancellation.
    /// Returning `None` keeps using the application-wide adapter.
    fn session_capture(&self) -> Option<Arc<dyn ScreenCapture>> {
        None
    }

    fn target_info(&self, target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError>;

    fn capture_full_target(&self, info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError>;

    fn capture_target_regions(
        &self,
        info: &CaptureTargetInfo,
        specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError>;

    /// How to read SDR colours from the images last captured for `info`'s
    /// target, when they are tone-mapped from HDR. `None` (the default) means
    /// the images already carry SDR colours.
    fn sdr_colors(&self, _info: &CaptureTargetInfo) -> Option<SdrColors> {
        None
    }

    /// Logs platform facts that explain capture behaviour for `info`'s
    /// target, such as the GPUs present and the one capture runs on. Called
    /// once at OCR session start, on the blocking pool, inside the session
    /// span. Implementations should log at `DEBUG` and skip the work when
    /// that level is disabled. The default reports nothing.
    fn log_session_diagnostics(&self, _info: &CaptureTargetInfo) {}
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopCapture;

impl ScreenCapture for NoopCapture {
    fn target_info(&self, _target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }

    fn capture_full_target(&self, _info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }

    fn capture_target_regions(
        &self,
        _info: &CaptureTargetInfo,
        _specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use gr_core::{RoiGeometry, RoiRect};

    fn info(target: CaptureTarget) -> CaptureTargetInfo {
        CaptureTargetInfo {
            target,
            width: 1920,
            height: 1080,
        }
    }

    fn spec(width: f64) -> RoiSpec {
        RoiSpec {
            rect: RoiRect {
                x: 0.0,
                y: 0.0,
                width,
                height: 1.0,
            },
            geometry: RoiGeometry::Stretch,
        }
    }

    #[test]
    fn noop_capture_is_unavailable() {
        let capture = NoopCapture;
        let target = CaptureTarget::Primary;
        let info = info(target.clone());
        assert!(matches!(
            capture.target_info(&target),
            Err(OcrError::CaptureUnavailable)
        ));
        assert!(matches!(
            capture.capture_full_target(&info),
            Err(OcrError::CaptureUnavailable)
        ));
        assert!(matches!(
            capture.capture_target_regions(&info, &[spec(1.0)]),
            Err(OcrError::CaptureUnavailable)
        ));
    }

    #[test]
    fn capture_target_regions_preserves_order() {
        let seen = Mutex::new(Vec::new());
        let capture = CountingCapture { seen: &seen };
        let specs = [spec(0.1), spec(0.3), spec(0.5)];
        let images = capture
            .capture_target_regions(&info(CaptureTarget::Primary), &specs)
            .unwrap();
        assert_eq!(images.len(), specs.len());
        assert_eq!(*seen.lock().unwrap(), specs.to_vec());
    }

    #[derive(Debug)]
    struct CountingCapture<'a> {
        seen: &'a Mutex<Vec<RoiSpec>>,
    }

    impl ScreenCapture for CountingCapture<'_> {
        fn target_info(&self, _target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
            unreachable!()
        }

        fn capture_full_target(&self, _info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
            unreachable!()
        }

        fn capture_target_regions(
            &self,
            _info: &CaptureTargetInfo,
            specs: &[RoiSpec],
        ) -> Result<Vec<DynamicImage>, OcrError> {
            self.seen.lock().unwrap().extend_from_slice(specs);
            Ok(specs
                .iter()
                .map(|_| DynamicImage::new_rgba8(1, 1))
                .collect())
        }
    }
}
