//! Non-Linux stub so the workspace builds on every target. The real adapter
//! is selected by `gr-os` only on Linux.

use gr_core::{CaptureTarget, CaptureTargetInfo, CaptureThumbnail, RoiSpec};
use gr_ocr::{OcrError, ScreenCapture};
use image::DynamicImage;

/// Width cap for picker thumbnails, kept identical to the Linux adapter.
pub const MAX_THUMB_WIDTH: u32 = 400;

/// Non-Linux stub with the same public surface as the real adapter.
#[derive(Debug, Default, Clone, Copy)]
pub struct LinuxCapture;

impl LinuxCapture {
    /// Constructs the stub.
    ///
    /// # Errors
    ///
    /// Never fails; the `Result` mirrors the real adapter's constructor.
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }
}

impl ScreenCapture for LinuxCapture {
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

/// Returns one "unsupported" thumbnail per requested target.
///
/// # Errors
///
/// Never fails; the `Result` mirrors the Linux adapter's batch signature.
pub fn capture_thumbnails(targets: &[CaptureTarget]) -> Result<Vec<CaptureThumbnail>, String> {
    Ok(targets
        .iter()
        .map(|target| CaptureThumbnail {
            target: target.clone(),
            jpeg_base64: None,
            error: Some("portal capture is only available on Linux".to_owned()),
        })
        .collect())
}
