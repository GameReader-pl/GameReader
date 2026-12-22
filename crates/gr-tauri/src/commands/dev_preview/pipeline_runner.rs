//! Generic helpers shared by the two dev-preview commands — ROI cropping,
//! preprocessing, the full-image `after_png` overlay (now using
//! `image::imageops::overlay` for a memcpy instead of a per-pixel loop),
//! and the gate delegation to `gr_ocr::pipeline::filter_lines_by_gates`.

use gr_core::{OcrSettings, RoiPreset, RoiSpec};
use gr_ocr::{filter_lines_by_gates, OcrTextLine, PreprocessPipeline};
use image::{imageops::overlay as img_overlay, DynamicImage, RgbaImage};

use crate::commands::dev_preview::encoding::encode_base64_png_rgba;
use crate::commands::dev_preview::types::{DevError, PreviewLine};

pub fn crop_roi(img: &DynamicImage, spec: &RoiSpec) -> Result<DynamicImage, DevError> {
    let pixels = spec.to_pixels(img.width(), img.height());
    if pixels.width == 0 || pixels.height == 0 {
        return Err(DevError::CaptureFailed("ROI region is zero-sized".into()));
    }
    Ok(img.crop_imm(
        pixels.x.max(0) as u32,
        pixels.y.max(0) as u32,
        pixels.width,
        pixels.height,
    ))
}

pub fn preprocess_roi(crop: &DynamicImage, roi: &RoiPreset) -> Result<DynamicImage, DevError> {
    // `Pipeline::process` takes the image by value; the ROI preview still needs
    // the original crop for its overlay, so clone once here.
    let img = PreprocessPipeline::from_steps(&roi.preprocessing)
        .process(crop.clone())
        .map_err(crate::commands::dev_preview::types::map_ocr_error)?;
    Ok(img)
}

/// Compose the full-image `after_png`: copy the source image, overwrite the
/// ROI pixel box with the preprocessed crop, encode as base64 PNG.
///
/// Uses `image::imageops::overlay` (memcpy) instead of a per-pixel `put_pixel`
/// loop. The ROI pixel-box bounds check is preserved
/// (`overlay_w = ow.min(rw)`) so an upscaler step that enlarges the
/// preprocessed image still cannot overflow the destination.
pub fn compose_overlay(
    src: &DynamicImage,
    spec: &RoiSpec,
    prepared_crop: &DynamicImage,
) -> Result<String, DevError> {
    let (sw, sh) = (src.width(), src.height());
    let pixels = spec.to_pixels(sw, sh);
    if pixels.width == 0 || pixels.height == 0 {
        return Err(DevError::CaptureFailed("ROI region is zero-sized".into()));
    }
    let x = pixels.x.max(0) as u32;
    let y = pixels.y.max(0) as u32;
    let rw = pixels.width;
    let rh = pixels.height;

    let mut canvas: RgbaImage = src.to_rgba8();
    let overlay_rgba: RgbaImage = prepared_crop.to_rgba8();
    let (ow, oh) = (overlay_rgba.width(), overlay_rgba.height());
    let overlay_w = ow.min(rw);
    let overlay_h = oh.min(rh);

    let sub = if overlay_w == ow && overlay_h == oh {
        overlay_rgba
    } else {
        image::imageops::crop_imm(&overlay_rgba, 0, 0, overlay_w, overlay_h).to_image()
    };

    img_overlay(&mut canvas, &sub, x as i64, y as i64);

    encode_base64_png_rgba(&canvas, sw, sh)
}

/// Apply production-pipeline gates. Delegates straight to
/// `gr_ocr::pipeline::filter_lines_by_gates` — single source of truth for
/// the dev preview ↔ live session parity.
///
/// `image_w` must be the width of the **preprocessed** crop that OCR ran on
/// (i.e. `preprocess_roi`'s output), since that is the coordinate space of
/// every line's bbox and the denominator for the center-line gate's bands.
pub fn apply_gates(
    lines: Vec<OcrTextLine>,
    settings: &OcrSettings,
    roi: &RoiPreset,
    image_w: u32,
) -> (Vec<PreviewLine>, Option<gr_ocr::RejectedLine>) {
    let pipeline_settings = gr_ocr::PipelineSettings::from_ocr_settings(settings);
    let filtered = filter_lines_by_gates(lines, &pipeline_settings, roi, image_w);
    let kept = filtered
        .kept
        .into_iter()
        .map(|l| PreviewLine {
            text: l.text,
            confidence: l.confidence,
            bbox: l.bbox,
            appearance: None,
        })
        .collect();
    (kept, filtered.rejected.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    use gr_core::RoiGeometry;
    use image::{Rgba, RgbaImage};

    fn full_frame_roi(name: &str) -> RoiPreset {
        RoiPreset {
            name: name.to_owned(),
            rect: gr_core::RoiRect {
                x: 0.25,
                y: 0.5,
                width: 0.5,
                height: 0.25,
            },
            geometry: RoiGeometry::Stretch,
            preprocessing: vec![],
            signal_detection: None,
            center_line_filter: None,
            line_appearance: None,
            strip_speaker_prefix: false,
            multi_line: None,
            speaker_label: None,
        }
    }

    fn spec_for(roi: &RoiPreset) -> RoiSpec {
        roi.spec()
    }

    fn solid_image(w: u32, h: u32, color: [u8; 4]) -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, Rgba(color)))
    }

    // -- crop_roi -------------------------------------------------------------

    #[test]
    fn crop_roi_extracts_the_expected_pixel_region() {
        let roi = full_frame_roi("subtitle-bottom");
        let spec = spec_for(&roi);
        let img = solid_image(100, 100, [1, 2, 3, 255]);
        let cropped = crop_roi(&img, &spec).unwrap();
        // rect is x=0.25,y=0.5,w=0.5,h=0.25 of a 100x100 image.
        assert_eq!((cropped.width(), cropped.height()), (50, 25));
    }

    #[test]
    fn crop_roi_floors_a_near_zero_rect_to_one_pixel_on_a_real_image() {
        // `RoiSpec::to_pixels` (via `RoiRect::scale_to`) floors any nonzero
        // target frame to at least 1x1, so a near-zero-area rect never
        // produces the crate's "zero-sized" error on a real capture.
        let roi = full_frame_roi("tiny");
        let mut spec = spec_for(&roi);
        spec.rect.width = 0.0;
        spec.rect.height = 0.0;
        let img = solid_image(100, 100, [0, 0, 0, 255]);
        let cropped = crop_roi(&img, &spec).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (1, 1));
    }

    #[test]
    fn crop_roi_rejects_a_zero_sized_region() {
        // `to_pixels` only ever produces a genuinely zero-sized box when the
        // *target* frame itself is zero-sized on an axis (a 0-pixel-wide or
        // -tall source image) — reachable if screen capture ever hands back
        // a degenerate frame.
        let roi = full_frame_roi("degenerate-target");
        let spec = spec_for(&roi);
        let img = solid_image(0, 10, [0, 0, 0, 0]);
        let err = crop_roi(&img, &spec).unwrap_err();
        assert!(matches!(err, DevError::CaptureFailed(_)));
    }

    #[test]
    fn crop_roi_stays_within_bounds_at_the_image_edge() {
        let roi = RoiPreset {
            rect: gr_core::RoiRect {
                x: 0.9,
                y: 0.9,
                width: 0.3,
                height: 0.3,
            },
            ..full_frame_roi("edge")
        };
        let spec = spec_for(&roi);
        let img = solid_image(100, 100, [5, 5, 5, 255]);
        let cropped = crop_roi(&img, &spec).unwrap();
        // The rect would run past the right/bottom edge; to_pixels clamps it
        // into the frame rather than letting crop_imm panic out of bounds.
        assert!(cropped.width() <= 100 && cropped.height() <= 100);
    }

    // -- preprocess_roi ---------------------------------------------------------

    #[test]
    fn preprocess_roi_with_no_steps_is_the_identity() {
        let roi = full_frame_roi("plain");
        let crop = solid_image(10, 8, [9, 8, 7, 255]);
        let processed = preprocess_roi(&crop, &roi).unwrap();
        assert_eq!(processed.to_rgba8(), crop.to_rgba8());
    }

    #[test]
    fn preprocess_roi_leaves_the_original_crop_untouched() {
        // preprocess_roi clones the crop internally so the caller's copy (used
        // for the ROI preview's overlay) stays intact.
        let roi = RoiPreset {
            preprocessing: vec![gr_core::PreprocessingStep::Grayscale],
            ..full_frame_roi("gray")
        };
        let crop = solid_image(4, 4, [200, 50, 10, 255]);
        let before = crop.to_rgba8();
        let _ = preprocess_roi(&crop, &roi).unwrap();
        assert_eq!(crop.to_rgba8(), before);
    }

    // -- compose_overlay ---------------------------------------------------------

    #[test]
    fn compose_overlay_writes_the_processed_crop_into_the_roi_box() {
        let roi = full_frame_roi("subtitle-bottom");
        let spec = spec_for(&roi);
        let src = solid_image(20, 20, [0, 0, 0, 255]);
        let processed = solid_image(10, 5, [255, 255, 255, 255]); // matches the 0.5x0.25 ROI box
        let b64 = compose_overlay(&src, &spec, &processed).unwrap();
        let bytes = BASE64.decode(&b64).unwrap();
        let out = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!((out.width(), out.height()), (20, 20));
        // Pixel inside the ROI box (x=5,y=10 for rect 0.25*20=5, 0.5*20=10) is white.
        assert_eq!(*out.get_pixel(5, 10), Rgba([255, 255, 255, 255]));
        // Pixel outside the ROI box stays the source's black.
        assert_eq!(*out.get_pixel(0, 0), Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn compose_overlay_clamps_an_oversized_processed_crop_to_the_roi_box() {
        // A preprocessing upscaler step can grow the crop; the overlay box
        // must clamp to the destination ROI bounds rather than overflow.
        let roi = full_frame_roi("subtitle-bottom");
        let spec = spec_for(&roi);
        let src = solid_image(20, 20, [1, 1, 1, 255]);
        let oversized = solid_image(50, 50, [9, 9, 9, 255]);
        let b64 = compose_overlay(&src, &spec, &oversized).unwrap();
        let bytes = BASE64.decode(&b64).unwrap();
        let out = image::load_from_memory(&bytes).unwrap();
        assert_eq!((out.width(), out.height()), (20, 20));
    }

    #[test]
    fn compose_overlay_rejects_a_zero_sized_roi() {
        // A 0-pixel-wide source frame forces `to_pixels` to produce a
        // genuinely zero-sized box regardless of the rect fraction.
        let roi = full_frame_roi("zero");
        let spec = spec_for(&roi);
        let src = solid_image(0, 10, [0, 0, 0, 0]);
        let processed = solid_image(1, 1, [0, 0, 0, 0]);
        let err = compose_overlay(&src, &spec, &processed).unwrap_err();
        assert!(matches!(err, DevError::CaptureFailed(_)));
    }

    // -- apply_gates ---------------------------------------------------------

    fn line(text: &str, confidence: f32) -> OcrTextLine {
        OcrTextLine {
            text: text.to_owned(),
            text_unstripped: None,
            confidence,
            bbox: None,
        }
    }

    #[test]
    fn apply_gates_keeps_lines_passing_both_gates() {
        let roi = full_frame_roi("subtitle-bottom");
        let settings = OcrSettings::default();
        let (kept, rejected) = apply_gates(vec![line("hello world", 0.9)], &settings, &roi, 100);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "hello world");
        assert_eq!(kept[0].confidence, 0.9);
        assert!(rejected.is_none());
    }

    #[test]
    fn apply_gates_rejects_low_confidence_lines_and_reports_why() {
        let roi = full_frame_roi("subtitle-bottom");
        let settings = OcrSettings::default(); // confidence_threshold defaults to 0.85
        let (kept, rejected) = apply_gates(vec![line("hello world", 0.1)], &settings, &roi, 100);
        assert!(kept.is_empty());
        let rejected = rejected.unwrap();
        assert_eq!(rejected.text, "hello world");
        assert!(matches!(
            rejected.reason,
            gr_ocr::RejectReason::LowConfidence
        ));
    }

    #[test]
    fn apply_gates_rejects_lines_shorter_than_min_text_length() {
        let roi = full_frame_roi("subtitle-bottom");
        let settings = OcrSettings::default(); // min_text_length defaults to 2
        let (kept, rejected) = apply_gates(vec![line("a", 0.9)], &settings, &roi, 100);
        assert!(kept.is_empty());
        assert!(matches!(
            rejected.unwrap().reason,
            gr_ocr::RejectReason::TooShort
        ));
    }

    #[test]
    fn apply_gates_preserves_bbox_through_the_preview_line_mapping() {
        let roi = full_frame_roi("subtitle-bottom");
        let settings = OcrSettings::default();
        let mut l = line("hello world", 0.9);
        l.bbox = Some([1.0, 2.0, 3.0, 4.0]);
        let (kept, _) = apply_gates(vec![l], &settings, &roi, 100);
        assert_eq!(kept[0].bbox, Some([1.0, 2.0, 3.0, 4.0]));
    }
}
