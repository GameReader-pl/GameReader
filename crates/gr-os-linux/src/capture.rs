//! `ScreenCapture` over the authorized portal stream.
//!
//! The adapter is stateless: the user picks a source once, the portal module
//! keeps the stream alive, and every live session/preview call resolves the
//! same opaque handle to the newest frame. Direct monitor/window targets are
//! deliberately unavailable on Linux; callers reach this path only after the
//! portal capability and a user selection.

use base64::Engine as _;
use gr_core::{CaptureTarget, CaptureTargetInfo, CaptureThumbnail, RoiSpec};
use gr_ocr::{OcrError, ScreenCapture};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, RgbaImage};

use crate::frame::{frame_region, Frame};
use crate::portal;

/// Width cap for picker thumbnails, matching the Windows picker contract.
pub const MAX_THUMB_WIDTH: u32 = 400;

/// Portal-backed screen capture. Cheap to clone and safe to share.
#[derive(Debug, Default, Clone, Copy)]
pub struct LinuxCapture;

impl LinuxCapture {
    /// Constructs the adapter. No portal session is opened until the user
    /// selects a source through `select_portal_capture_target`.
    ///
    /// # Errors
    ///
    /// Never fails; the signature mirrors the Windows facade so the
    /// composition root can choose an adapter without platform knowledge.
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }

    /// Captures a full frame for the target, if it is a live portal handle.
    fn full_frame(&self, target: &CaptureTarget) -> Result<Frame, OcrError> {
        let id = portal_id(target)?;
        portal::frames_for(id)
            .map_err(OcrError::CaptureFailed)?
            .latest_frame()
            .map_err(OcrError::CaptureFailed)
    }
}

impl ScreenCapture for LinuxCapture {
    fn target_info(&self, target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        let id = portal_id(target)?;
        let (width, height) = portal::dimensions(id).map_err(OcrError::CaptureFailed)?;
        Ok(CaptureTargetInfo {
            target: target.clone(),
            width,
            height,
        })
    }

    fn capture_full_target(&self, info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        let frame = self.full_frame(&info.target)?;
        frame_to_image(frame)
    }

    fn capture_target_regions(
        &self,
        info: &CaptureTargetInfo,
        specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        if specs.is_empty() {
            return Ok(Vec::new());
        }
        let frame = self.full_frame(&info.target)?;
        let width = frame.width;
        let height = frame.height;
        specs
            .iter()
            .map(|spec| frame_region(&frame, spec.to_pixels(width, height)))
            .collect()
    }
}

/// Captures one JPEG thumbnail per target. A target that is not a live portal
/// handle (or whose stream has gone) gets a per-target error, matching the
/// Windows picker's "one failure never fails the batch" contract.
pub fn capture_thumbnails(targets: &[CaptureTarget]) -> Result<Vec<CaptureThumbnail>, String> {
    let capture = LinuxCapture::new()?;
    Ok(targets
        .iter()
        .map(|target| match thumbnail(&capture, target) {
            Ok(jpeg_base64) => CaptureThumbnail {
                target: target.clone(),
                jpeg_base64: Some(jpeg_base64),
                error: None,
            },
            Err(error) => CaptureThumbnail {
                target: target.clone(),
                jpeg_base64: None,
                error: Some(error),
            },
        })
        .collect())
}

fn thumbnail(capture: &LinuxCapture, target: &CaptureTarget) -> Result<String, String> {
    let frame = capture
        .full_frame(target)
        .map_err(|error| error.to_string())?;
    let image = frame_to_image(frame).map_err(|error| error.to_string())?;
    let (width, height) = thumbnail_dimensions(image.width(), image.height());
    let thumbnail = image.thumbnail(width, height);
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 80)
        .encode_image(&thumbnail)
        .map_err(|error| format!("JPEG encode failed: {error}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(jpeg))
}

/// Fits `width × height` into the thumbnail width cap, preserving aspect
/// ratio and refusing to upscale.
fn thumbnail_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width <= MAX_THUMB_WIDTH {
        return (width.max(1), height.max(1));
    }
    let height = (u64::from(height) * u64::from(MAX_THUMB_WIDTH) / u64::from(width))
        .max(1)
        .min(u64::from(u32::MAX)) as u32;
    (MAX_THUMB_WIDTH, height)
}

fn portal_id(target: &CaptureTarget) -> Result<&str, OcrError> {
    match target {
        CaptureTarget::Portal { id, .. } => Ok(id),
        other => Err(OcrError::CaptureFailed(format!(
            "Linux capture requires a source selected through the desktop portal, not {other:?}"
        ))),
    }
}

fn frame_to_image(frame: Frame) -> Result<DynamicImage, OcrError> {
    let image =
        RgbaImage::from_raw(frame.width, frame.height, frame.rgba.to_vec()).ok_or_else(|| {
            OcrError::CaptureFailed(format!(
                "portal frame {}x{} does not match its RGBA buffer",
                frame.width, frame.height
            ))
        })?;
    Ok(DynamicImage::ImageRgba8(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_portal_targets_are_rejected_with_a_clear_message() {
        let error = portal_id(&CaptureTarget::Primary).unwrap_err();
        assert!(error.to_string().contains("desktop portal"), "{error}");
    }

    #[test]
    fn thumbnail_dimensions_preserve_aspect_ratio_and_never_upscale() {
        assert_eq!(thumbnail_dimensions(1920, 1080), (400, 225));
        assert_eq!(thumbnail_dimensions(400, 300), (400, 300));
        assert_eq!(thumbnail_dimensions(320, 200), (320, 200));
        assert_eq!(thumbnail_dimensions(1000, 1000), (400, 400));
    }
}
