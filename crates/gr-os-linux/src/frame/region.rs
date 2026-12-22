//! ROI extraction from a portal frame.
//!
//! Cropping straight from the frame's shared RGBA rows avoids materialising a
//! second full-screen `DynamicImage` (14.7 MiB at 2560x1440) before a typical
//! subtitle strip is cut out. The frame itself is an `Arc<[u8]>` owned by the
//! stream slot; only the requested rows are copied here.

use gr_core::PixelRect;
use gr_ocr::OcrError;
use image::{DynamicImage, RgbaImage};

use super::Frame;

/// Copies one ROI out of the last portal frame.
///
/// The rectangle comes from [`gr_core::RoiSpec::to_pixels`], so it is already
/// resolved against the frame dimensions. Every bound and buffer size is
/// checked before a row is copied; malformed or out-of-frame rectangles are
/// errors, never a zero-size success.
pub(crate) fn frame_region(frame: &Frame, rect: PixelRect) -> Result<DynamicImage, OcrError> {
    let frame_width = usize::try_from(frame.width)
        .map_err(|_| OcrError::CaptureFailed("portal frame width does not fit usize".to_owned()))?;
    let frame_height = usize::try_from(frame.height).map_err(|_| {
        OcrError::CaptureFailed("portal frame height does not fit usize".to_owned())
    })?;
    let x = usize::try_from(rect.x)
        .map_err(|_| OcrError::CaptureFailed("portal ROI x is negative".to_owned()))?;
    let y = usize::try_from(rect.y)
        .map_err(|_| OcrError::CaptureFailed("portal ROI y is negative".to_owned()))?;
    let width = usize::try_from(rect.width)
        .map_err(|_| OcrError::CaptureFailed("portal ROI width does not fit usize".to_owned()))?;
    let height = usize::try_from(rect.height)
        .map_err(|_| OcrError::CaptureFailed("portal ROI height does not fit usize".to_owned()))?;

    let x_end = x
        .checked_add(width)
        .ok_or_else(|| OcrError::CaptureFailed("portal ROI x extent overflowed".to_owned()))?;
    let y_end = y
        .checked_add(height)
        .ok_or_else(|| OcrError::CaptureFailed("portal ROI y extent overflowed".to_owned()))?;
    if width == 0
        || height == 0
        || x_end > frame_width
        || y_end > frame_height
        || frame.rgba.len() != frame_width.saturating_mul(frame_height).saturating_mul(4)
    {
        return Err(OcrError::CaptureFailed(format!(
            "portal ROI {}x{}+{}+{} is outside the {}x{} frame",
            rect.width, rect.height, rect.x, rect.y, frame.width, frame.height
        )));
    }

    let row_bytes = width
        .checked_mul(4)
        .ok_or_else(|| OcrError::CaptureFailed("portal ROI row size overflowed".to_owned()))?;
    let capacity = row_bytes
        .checked_mul(height)
        .ok_or_else(|| OcrError::CaptureFailed("portal ROI buffer size overflowed".to_owned()))?;
    let source_stride = frame_width
        .checked_mul(4)
        .ok_or_else(|| OcrError::CaptureFailed("portal frame stride overflowed".to_owned()))?;
    let mut rgba = Vec::with_capacity(capacity);
    for row in y..y_end {
        let start = row * source_stride + x * 4;
        rgba.extend_from_slice(&frame.rgba[start..start + row_bytes]);
    }

    RgbaImage::from_raw(rect.width, rect.height, rgba)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| {
            OcrError::CaptureFailed(format!(
                "portal ROI {}x{} does not match its copied RGBA buffer",
                rect.width, rect.height
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn striped_frame(width: u32, height: u32) -> Frame {
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|pixel| {
                let value = u8::try_from(pixel % 251).unwrap();
                [value, value.wrapping_add(1), value.wrapping_add(2), 255]
            })
            .collect();
        Frame {
            width,
            height,
            rgba: std::sync::Arc::new(rgba),
        }
    }

    fn full_image(frame: &Frame) -> DynamicImage {
        DynamicImage::ImageRgba8(
            RgbaImage::from_raw(frame.width, frame.height, frame.rgba.to_vec())
                .expect("test frame matches its dimensions"),
        )
    }

    #[test]
    fn region_crop_matches_a_full_image_crop_and_preserves_rows() {
        let frame = striped_frame(5, 4);
        let rect = PixelRect {
            x: 1,
            y: 1,
            width: 3,
            height: 2,
        };
        let region = frame_region(&frame, rect).unwrap();
        let full = full_image(&frame);
        let expected = image::imageops::crop_imm(
            full.as_rgba8().expect("RGBA frame"),
            u32::try_from(rect.x).unwrap(),
            u32::try_from(rect.y).unwrap(),
            rect.width,
            rect.height,
        )
        .to_image();
        assert_eq!(region.as_rgba8().unwrap(), &expected);
    }

    #[test]
    fn region_crop_rejects_rectangles_outside_the_frame() {
        let frame = striped_frame(5, 4);
        let outside = PixelRect {
            x: 4,
            y: 3,
            width: 2,
            height: 2,
        };
        let error = frame_region(&frame, outside).unwrap_err().to_string();
        assert!(error.contains("outside"), "{error}");
    }

    #[test]
    fn region_crop_rejects_a_frame_with_a_mismatched_buffer() {
        let frame = Frame {
            width: 5,
            height: 4,
            rgba: std::sync::Arc::new(vec![0; 3]),
        };
        let error = frame_region(
            &frame,
            PixelRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("outside"), "{error}");
    }
}
