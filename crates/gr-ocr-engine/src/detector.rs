//! Text detection: frame → scored quads → crops.

use image::{DynamicImage, GenericImageView};

use crate::backend::InferenceBackend;
use crate::boxes::Quad;
use crate::crop;
use crate::det_postprocess::DetPostprocess;
use crate::det_preprocess::{self, DetPreprocess};
use crate::error::{EngineError, EngineResult};
use crate::manifest::DetSpec;
use crate::tensor::Shape;

/// One detected text region, in source-image coordinates.
#[derive(Debug, Clone)]
pub struct DetectedBox {
    /// The region's quadrilateral, clamped to the source bounds.
    pub quad: Quad,
    /// Mean DB probability over the region, in `0..=1`.
    ///
    /// Unlike the `ocr-rs` engine this replaces — which hardcoded every score to
    /// `1.0`, making `box_thresh` unreachable — this is a real measurement.
    pub score: f32,
}

impl DetectedBox {
    /// `[left, top, right, bottom]`, matching `gr_ocr::DetectedCrop::bbox`.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        self.quad.bounds().map(f64::from)
    }
}

/// One detection session, re-pinned to whichever geometry the frame needs.
///
/// A session pinned per ROI geometry is expensive: measured against the shipped
/// detector (`tests/arena_budget.rs` in `gr-ocr-mnn`) an arena runs 23.9 MB at
/// 64x640, 42.9 MB at 192x960 and 61.5 MB at 320x960, and a multi-ROI preset
/// pays that per distinct ROI size while a resized window or a dragged overlay
/// adds more.
///
/// Resizing one session instead costs the largest geometry it has held rather
/// than the sum, for ~0.4 ms per change against a 5-25 ms forward pass. Every
/// tick cycles through all of a preset's ROIs, so with more than one ROI this
/// resizes on each — still far cheaper than holding a separate arena each.
const DETECTOR_POOL_CAPACITY: usize = 1;

/// Runs DB text detection over a backend.
#[derive(Debug)]
pub struct Detector {
    backend: Box<dyn InferenceBackend>,
    spec: DetSpec,
    pre: DetPreprocess,
    post: DetPostprocess,
}

impl Detector {
    /// Loads **only** the detection model described by `manifest`.
    ///
    /// The recognition weights are never touched, so a caller that wants the
    /// two stages as independent objects — separate models, separate backends,
    /// separate runtimes — pairs this with [`crate::Recognizer::load`] instead
    /// of going through [`crate::OcrEngine`].
    ///
    /// # Errors
    /// Returns [`EngineError::ModelLoad`] if the detection model cannot be
    /// loaded.
    pub fn load(
        manifest: &crate::manifest::ModelManifest,
        factory: &dyn crate::backend::BackendFactory,
    ) -> EngineResult<Self> {
        let backend = factory.open_capped(&manifest.det_path(), &[], DETECTOR_POOL_CAPACITY)?;
        tracing::debug!(file = crate::manifest::DET_FILE, "detector loaded");
        Ok(Self::new(backend, manifest.det.clone()))
    }

    /// Wraps a backend that has the detection model loaded.
    #[must_use]
    pub fn new(backend: Box<dyn InferenceBackend>, spec: DetSpec) -> Self {
        Self {
            backend,
            spec,
            pre: DetPreprocess::new(),
            post: DetPostprocess::new(),
        }
    }

    /// The detection parameters in force.
    #[must_use]
    pub fn spec(&self) -> &DetSpec {
        &self.spec
    }

    /// Replaces the detection parameters without touching the loaded model.
    ///
    /// Everything except the input geometry takes effect immediately;
    /// `limit_side_len` and `align` change which shapes the backend is asked
    /// for, which an open pool absorbs and a sealed one rejects.
    pub fn set_spec(&mut self, spec: DetSpec) {
        self.spec = spec;
    }

    /// Detects text regions in `img`.
    ///
    /// # Errors
    /// Returns [`EngineError::Image`] if the frame cannot be resized,
    /// [`EngineError::UnsupportedShape`] if the backend refuses the geometry, or
    /// [`EngineError::Inference`] if the forward pass fails.
    pub fn detect(&mut self, img: &DynamicImage) -> EngineResult<Vec<DetectedBox>> {
        let (src_w, src_h) = img.dimensions();
        let geom = det_preprocess::plan(&self.spec, src_w, src_h)?;
        let shape = Shape::nchw(1, 3, geom.input_h as usize, geom.input_w as usize)?;

        let (pre, spec) = (&mut self.pre, &self.spec);
        let probs = self
            .backend
            .infer(shape, &mut |buf| pre.fill(img, geom, spec, buf))?;

        let scored = self.post.extract(&probs, &self.spec)?;

        // No score gate here. `box_thresh` has already dropped everything below
        // it inside `DetPostprocess::extract`, on the same measurement, so a
        // second floor over the survivors could only ever be a *stricter* one —
        // and DB's score is a mean over the box rect including the gaps between
        // glyphs, so stricter deletes correct subtitle lines. See `DetSpec`.
        let (sx, sy) = (geom.scale_x(), geom.scale_y());
        let (w, h) = (src_w as f32, src_h as f32);
        Ok(scored
            .into_iter()
            .map(|s| DetectedBox {
                quad: s.quad.scaled(sx, sy).clamped(w, h),
                score: s.score,
            })
            .collect())
    }

    /// Detects text regions and cuts each one out of `img`.
    ///
    /// # Errors
    /// As [`Detector::detect`], plus [`EngineError::Image`] if a crop is
    /// degenerate.
    pub fn detect_and_crop(
        &mut self,
        img: &DynamicImage,
    ) -> EngineResult<Vec<(DetectedBox, DynamicImage)>> {
        let boxes = self.detect(img)?;
        let mut out = Vec::with_capacity(boxes.len());
        for b in boxes {
            match crop::extract(img, &b.quad) {
                Ok(image) => out.push((b, image)),
                // A box clamped flat against the frame edge is not worth failing
                // the whole frame over.
                Err(EngineError::Image(what)) => {
                    tracing::debug!(reason = %what, "dropping degenerate crop");
                }
                Err(other) => return Err(other),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockBackend;
    use image::GrayImage;

    /// A backend that returns a probability map with one bright rectangle.
    fn backend_with_blob(w: usize, h: usize, rect: (usize, usize, usize, usize)) -> MockBackend {
        let mut data = vec![0.0_f32; w * h];
        let (x0, y0, x1, y1) = rect;
        for y in y0..=y1 {
            for x in x0..=x1 {
                data[y * w + x] = 0.9;
            }
        }
        let shape = Shape::new(&[1, 1, h as i32, w as i32]).expect("valid shape");
        MockBackend::new(data, shape).expect("matching lengths")
    }

    /// Pins the side-length budget so these tests describe the mapping rules
    /// rather than whatever the tuned default happens to be.
    fn spec() -> DetSpec {
        DetSpec {
            unclip_ratio: 0.0001,
            min_box_side: 1.0,
            limit_side_len: 960,
            ..DetSpec::default()
        }
    }

    #[test]
    fn detection_maps_boxes_back_into_source_coordinates() {
        // Source 128x64 resizes to itself (both under the 960 budget and
        // already 32-aligned), so detector and source coordinates coincide.
        let img = DynamicImage::ImageLuma8(GrayImage::new(128, 64));
        let backend = backend_with_blob(128, 64, (20, 10, 60, 30));
        let mut det = Detector::new(Box::new(backend), spec());

        let boxes = det.detect(&img).expect("detects");
        assert_eq!(boxes.len(), 1);
        let b = boxes[0].bounds();
        assert!((b[0] - 20.0).abs() <= 1.5, "left {}", b[0]);
        assert!((b[2] - 60.0).abs() <= 1.5, "right {}", b[2]);
        assert!(boxes[0].score > 0.8, "score {}", boxes[0].score);
    }

    #[test]
    fn boxes_are_rescaled_when_the_frame_is_downscaled_for_detection() {
        // 1920x128 exceeds the 960 budget, so the detector runs at 960x64 and
        // every coordinate must be doubled on the way back.
        let img = DynamicImage::ImageLuma8(GrayImage::new(1920, 128));
        let backend = backend_with_blob(960, 64, (100, 20, 300, 40));
        let mut det = Detector::new(Box::new(backend), spec());

        let boxes = det.detect(&img).expect("detects");
        assert_eq!(boxes.len(), 1);
        let b = boxes[0].bounds();
        assert!((b[0] - 200.0).abs() <= 4.0, "left {}", b[0]);
        assert!((b[2] - 600.0).abs() <= 4.0, "right {}", b[2]);
    }

    #[test]
    fn the_backend_is_asked_for_exactly_one_aligned_nchw_shape() {
        // The real subtitle geometry: 1104x223 must become 960x192 (32-aligned).
        // Restricting the mock to that one shape makes any other request fail.
        let img = DynamicImage::ImageLuma8(GrayImage::new(1104, 223));
        let only = Shape::nchw(1, 3, 192, 960).expect("valid shape");
        let backend =
            backend_with_blob(960, 192, (10, 10, 40, 30)).with_supported_shapes(vec![only]);
        let mut det = Detector::new(Box::new(backend), spec());
        det.detect(&img)
            .expect("detector must ask for the aligned shape");
    }

    #[test]
    fn boxes_never_escape_the_source_bounds() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(64, 64));
        // A blob flush against the right and bottom edges; unclip pushes out.
        let mut s = spec();
        s.unclip_ratio = 2.0;
        let backend = backend_with_blob(64, 64, (40, 40, 63, 63));
        let mut det = Detector::new(Box::new(backend), s);

        let boxes = det.detect(&img).expect("detects");
        for b in boxes {
            let bounds = b.bounds();
            assert!(bounds[0] >= 0.0 && bounds[1] >= 0.0, "{bounds:?}");
            assert!(bounds[2] <= 64.0 && bounds[3] <= 64.0, "{bounds:?}");
        }
    }

    #[test]
    fn an_empty_probability_map_detects_nothing() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(64, 64));
        let shape = Shape::new(&[1, 1, 64, 64]).expect("valid shape");
        let backend = MockBackend::new(vec![0.0; 64 * 64], shape).expect("matching lengths");
        let mut det = Detector::new(Box::new(backend), spec());
        assert!(det.detect(&img).expect("detects").is_empty());
    }

    #[test]
    fn detect_and_crop_returns_one_image_per_box() {
        let img = DynamicImage::ImageLuma8(GrayImage::from_pixel(128, 64, image::Luma([200])));
        let backend = backend_with_blob(128, 64, (20, 10, 60, 30));
        let mut det = Detector::new(Box::new(backend), spec());

        let pairs = det.detect_and_crop(&img).expect("detects");
        assert_eq!(pairs.len(), 1);
        let (b, crop) = &pairs[0];
        let (cw, ch) = crop.dimensions();
        let bounds = b.bounds();
        assert!((cw as f64 - (bounds[2] - bounds[0])).abs() <= 2.0);
        assert!((ch as f64 - (bounds[3] - bounds[1])).abs() <= 2.0);
    }

    #[test]
    fn box_thresh_is_the_only_score_gate_a_crop_has_to_clear() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(128, 64));
        // A solid blob at middling probability: above `thresh` so it forms a
        // component, but averaging to ~0.55 — the same shape of number a real
        // text line produces, because DB's score averages the inter-glyph gaps
        // in too.
        let mut data = vec![0.0_f32; 128 * 64];
        for y in 10..30 {
            for x in 20..60 {
                data[y * 128 + x] = 0.55;
            }
        }
        let shape = Shape::new(&[1, 1, 64, 128]).expect("valid shape");
        let backend = MockBackend::new(data, shape).expect("matching lengths");

        let mut permissive = spec();
        permissive.box_thresh = 0.1;
        let mut det = Detector::new(Box::new(backend), permissive);
        let boxes = det.detect(&img).expect("detects");
        assert_eq!(boxes.len(), 1);
        let score = boxes[0].score;
        assert!(
            (0.2..0.8).contains(&score),
            "expected a mid-range score to gate against, got {score}"
        );

        // A box that clears `box_thresh` reaches the recognizer, full stop —
        // there is no second floor applied to the survivors.
        let mut at_the_score = spec();
        at_the_score.box_thresh = score;
        det.set_spec(at_the_score);
        assert_eq!(det.detect(&img).expect("detects").len(), 1);

        // And raising `box_thresh` past the score is what drops it.
        let mut strict = spec();
        strict.box_thresh = score + 0.01;
        det.set_spec(strict);
        assert!(det.detect(&img).expect("detects").is_empty());
    }

    #[test]
    fn box_thresh_defaults_to_the_published_v6_value() {
        // Not 0.80. DB's score is a mean over the box rect including the gaps
        // between glyphs, so correctly detected subtitle lines measure 0.663 and
        // 0.882 on tweaks/gta3de — an 0.80 floor deletes the first one.
        let s = DetSpec::default();
        assert!((s.box_thresh - 0.45).abs() < f32::EPSILON);
    }

    #[test]
    fn set_spec_changes_thresholds_without_reloading() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(128, 64));
        let backend = backend_with_blob(128, 64, (20, 10, 60, 30));
        let mut det = Detector::new(Box::new(backend), spec());
        assert_eq!(det.detect(&img).expect("detects").len(), 1);

        let mut strict = spec();
        strict.box_thresh = 0.99; // above the mock's 0.9
        det.set_spec(strict);
        assert!(det.detect(&img).expect("detects").is_empty());
    }
}
