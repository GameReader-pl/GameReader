//! The composed pipeline: detect regions, then recognize each one.

use image::DynamicImage;

use crate::backend::BackendFactory;
use crate::detector::Detector;
use crate::error::EngineResult;
use crate::manifest::ModelManifest;
use crate::recognizer::Recognizer;
use crate::tensor::Shape;

/// One recognized line: its text, confidence, and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    /// The recognized text.
    pub text: String,
    /// Mean per-character confidence from the CTC decode.
    pub confidence: f32,
    /// Source-image bounds, `[left, top, right, bottom]`.
    pub bbox: [f64; 4],
    /// The detector's own confidence in the region.
    pub det_score: f32,
}

/// Detection plus recognition over one model set.
///
/// The two stages own separate backends but the same [`BackendFactory`], so a
/// factory that shares configuration (as the MNN one does) applies it to both.
#[derive(Debug)]
pub struct OcrEngine {
    detector: Detector,
    recognizer: Recognizer,
    manifest: ModelManifest,
}

impl OcrEngine {
    /// Loads both models described by `manifest` through `factory`.
    ///
    /// **Almost nothing is pre-allocated.** Both stages open with an empty
    /// shape list and grow on first use, except for one recognition session at
    /// the smallest bucket shape, which [`Recognizer::load`] creates to check
    /// the model's class count against the charset. The bucket tables still
    /// bound the working set — that is what stops MNN's arenas ratcheting —
    /// but they bound it at the cross-product, and instantiating that whole
    /// cross-product up front is far more expensive than the shapes any real
    /// ROI actually visits: pre-creating all 24 recognition buckets cost 650 MB
    /// of RSS against the ~90 MB a subtitle stream needs, because each session
    /// carries its own arena. Use [`OcrEngine::rec_shapes`] with a backend's
    /// own warm-up if a caller genuinely wants the rest preloaded too.
    ///
    /// # Errors
    /// Returns [`crate::EngineError::ModelLoad`] if either model cannot be
    /// loaded, or [`crate::EngineError::Charset`] if the charset is unusable or
    /// disagrees with the recognizer's class count.
    pub fn load(manifest: ModelManifest, factory: &dyn BackendFactory) -> EngineResult<Self> {
        let detector = Detector::load(&manifest, factory)?;
        let recognizer = Recognizer::load(&manifest, factory)?;

        tracing::info!(
            family = %manifest.family,
            tier = %manifest.tier,
            labels = recognizer.charset().len(),
            "OCR engine loaded"
        );

        Ok(Self {
            detector,
            recognizer,
            manifest,
        })
    }

    /// The manifest this engine was built from.
    #[must_use]
    pub fn manifest(&self) -> &ModelManifest {
        &self.manifest
    }

    /// The detection stage.
    pub fn detector(&mut self) -> &mut Detector {
        &mut self.detector
    }

    /// The recognition stage.
    pub fn recognizer(&mut self) -> &mut Recognizer {
        &mut self.recognizer
    }

    /// Runs the whole pipeline over one frame.
    ///
    /// # Errors
    /// Propagates any detection or recognition failure.
    pub fn read(&mut self, img: &DynamicImage) -> EngineResult<Vec<OcrLine>> {
        let detected = self.detector.detect_and_crop(img)?;
        if detected.is_empty() {
            return Ok(Vec::new());
        }

        let crops: Vec<&DynamicImage> = detected.iter().map(|(_, image)| image).collect();
        let lines = self.recognizer.recognize(&crops)?;

        Ok(detected
            .iter()
            .zip(lines)
            .map(|((b, _), line)| OcrLine {
                text: line.text,
                confidence: line.confidence,
                bbox: b.bounds(),
                det_score: b.score,
            })
            .collect())
    }

    /// Every recognition shape the manifest permits, for a caller that wants to
    /// warm a pool.
    ///
    /// # Errors
    /// Returns [`crate::EngineError::UnsupportedShape`] if a bucket combination
    /// is not a valid shape.
    pub fn rec_shapes(&self) -> EngineResult<Vec<Shape>> {
        self.manifest.rec_shapes()
    }
}

#[cfg(test)]
impl OcrEngine {
    fn recognizer_charset_len(&self) -> usize {
        self.recognizer.charset().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{InferenceBackend, MockBackend};
    use crate::error::EngineError;
    use image::GrayImage;
    use std::path::Path;

    /// Hands out a detection map for the first call and CTC logits after.
    struct TwoStageFactory {
        det: Vec<f32>,
        det_shape: Shape,
        rec: Vec<f32>,
        rec_shape: Shape,
    }

    impl BackendFactory for TwoStageFactory {
        fn open(&self, path: &Path, _shapes: &[Shape]) -> EngineResult<Box<dyn InferenceBackend>> {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let backend = if name.starts_with("det") {
                MockBackend::new(self.det.clone(), self.det_shape)?
            } else {
                MockBackend::new(self.rec.clone(), self.rec_shape)?
            };
            Ok(Box::new(backend))
        }
    }

    fn write_model_set(dir: &Path) -> ModelManifest {
        std::fs::create_dir_all(dir).expect("creates dir");
        std::fs::write(dir.join("keys.txt"), "a\nb\nc\n").expect("writes charset");
        std::fs::write(dir.join("det.mnn"), b"stub").expect("writes det");
        std::fs::write(dir.join("rec.mnn"), b"stub").expect("writes rec");

        let mut config = ModelManifest::for_dir(dir).expect("built-in config is valid");
        // Tight geometry so these tests assert on raw boxes, and one batch
        // bucket so the mock backend sees a single shape.
        config.det.unclip_ratio = 0.0001;
        config.det.min_box_side = 1.0;
        config.rec.batch_buckets = vec![1];
        config
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gr-ocr-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn load_reads_the_manifest_and_charset_from_disk() {
        let dir = temp_dir("load");
        let manifest = write_model_set(&dir);
        assert_eq!(manifest.family, "ppocr-v6");

        let det_shape = Shape::new(&[1, 1, 64, 128]).expect("valid shape");
        // 5 labels: blank, a, b, c, space.
        let rec_shape = Shape::new(&[1, 1, 5]).expect("valid shape");
        let factory = TwoStageFactory {
            det: vec![0.0; 64 * 128],
            det_shape,
            rec: vec![0.0, 0.9, 0.0, 0.0, 0.0],
            rec_shape,
        };

        let engine = OcrEngine::load(manifest, &factory).expect("loads");
        assert_eq!(engine.recognizer_charset_len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_charset_model_mismatch_is_caught_at_load_not_on_every_frame() {
        let dir = temp_dir("mismatch");
        let manifest = write_model_set(&dir);

        let det_shape = Shape::new(&[1, 1, 64, 128]).expect("valid shape");
        // The recognizer emits 99 classes; keys.txt (written by
        // `write_model_set`) only has 5 labels.
        let rec_shape = Shape::new(&[1, 1, 99]).expect("valid shape");
        let factory = TwoStageFactory {
            det: vec![0.0; 64 * 128],
            det_shape,
            rec: vec![0.0; 99],
            rec_shape,
        };

        let err = OcrEngine::load(manifest, &factory).expect_err("mismatch is fatal at load");
        assert!(matches!(err, EngineError::Charset(_)), "{err:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_joins_detection_geometry_to_recognized_text() {
        let dir = temp_dir("read");
        let manifest = write_model_set(&dir);

        // One bright blob in the middle of a 128x64 map.
        let mut det = vec![0.0_f32; 64 * 128];
        for y in 20..40 {
            for x in 30..90 {
                det[y * 128 + x] = 0.9;
            }
        }
        let det_shape = Shape::new(&[1, 1, 64, 128]).expect("valid shape");
        // Two timesteps decoding to "ab".
        let rec_shape = Shape::new(&[1, 2, 5]).expect("valid shape");
        let mut rec = vec![0.0_f32; 10];
        rec[1] = 0.9; // t=0 -> 'a'
        rec[5 + 2] = 0.8; // t=1 -> 'b'

        let factory = TwoStageFactory {
            det,
            det_shape,
            rec,
            rec_shape,
        };
        let mut engine = OcrEngine::load(manifest, &factory).expect("loads");

        let img = DynamicImage::ImageLuma8(GrayImage::from_pixel(128, 64, image::Luma([180])));
        let lines = engine.read(&img).expect("reads");

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "ab");
        assert!(lines[0].det_score > 0.8, "det {}", lines[0].det_score);
        assert!(lines[0].confidence > 0.8, "rec {}", lines[0].confidence);
        assert!(
            lines[0].bbox[0] >= 29.0 && lines[0].bbox[2] <= 91.0,
            "{:?}",
            lines[0].bbox
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_frame_with_no_text_skips_recognition_entirely() {
        let dir = temp_dir("empty");
        let manifest = write_model_set(&dir);
        let det_shape = Shape::new(&[1, 1, 64, 128]).expect("valid shape");
        let rec_shape = Shape::new(&[1, 1, 5]).expect("valid shape");
        let factory = TwoStageFactory {
            det: vec![0.0; 64 * 128],
            det_shape,
            rec: vec![0.0; 5],
            rec_shape,
        };
        let mut engine = OcrEngine::load(manifest, &factory).expect("loads");

        let img = DynamicImage::ImageLuma8(GrayImage::new(128, 64));
        assert!(engine.read(&img).expect("reads").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_without_the_weights_is_reported() {
        let dir = temp_dir("missing");
        assert!(matches!(
            ModelManifest::for_dir(&dir),
            Err(EngineError::Manifest(_))
        ));
    }

    #[test]
    fn rec_shapes_covers_the_manifest_bucket_tables() {
        let dir = temp_dir("shapes");
        let manifest = write_model_set(&dir);
        let shapes = manifest.rec_shapes().expect("valid shapes");
        assert_eq!(
            shapes.len(),
            manifest.rec.batch_buckets.len() * manifest.rec.width_buckets.len()
        );
        assert!(shapes
            .iter()
            .all(|s| s.dim(1) == Some(3) && s.dim(2) == Some(manifest.rec.height as usize)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
