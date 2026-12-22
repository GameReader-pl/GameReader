//! OCR model abstractions and the production engine.
//!
//! Detection and recognition are two independent single-instance models, each
//! with its own trait so they can live in different pipeline stages (detection
//! in the pre-inference gate, recognition in the inference thread) and be
//! swapped for mocks in tests.
//!
//! `GrDetector` / `GrRecognizer` below are the production pair, over
//! `gr-ocr-engine` (behind `feature = "mnn"`); `MockDetector` /
//! `MockRecognizer` in `mocks.rs` are the test doubles. Each model is
//! single-threaded by contract; call sites wrap it in `spawn_blocking` and
//! serialize access with a `parking_lot::Mutex`.

#[cfg(feature = "mnn")]
use std::path::Path;

#[cfg(feature = "mnn")]
use gr_ocr_engine::{
    Detector, MemoryMode, MnnBackendFactory, ModelManifest, PowerMode, Precision, Recognizer,
    RuntimeConfig,
};
use image::DynamicImage;
#[cfg(feature = "mnn")]
use parking_lot::Mutex;
#[cfg(feature = "mnn")]
use tracing::info;

use crate::types::{OcrError, OcrTextLine};

/// Result alias for every fallible operation on these traits.
pub type OcrResult<T> = Result<T, OcrError>;

/// A detected text region: the cropped image plus its source bounding box
/// (`[left, top, right, bottom]`, pixel coordinates in the input image).
#[derive(Debug, Clone)]
pub struct DetectedCrop {
    pub image: DynamicImage,
    pub bbox: [f64; 4],
}

/// One recognized crop — text + confidence. The caller re-attaches the source
/// bbox by zipping these back onto the `DetectedCrop`s they came from.
#[derive(Debug, Clone)]
pub struct RecognizedText {
    pub text: String,
    pub confidence: f32,
}

/// Text detector: hand it a (preprocessed) image, get back the cropped text
/// regions. Returning an empty vec means "no text here" — the pre-inference
/// gate treats that as a dropped frame. Single-threaded by contract.
pub trait TextDetector: Send + std::fmt::Debug {
    fn detect(&self, img: &DynamicImage) -> OcrResult<Vec<DetectedCrop>>;
    fn is_loaded(&self) -> bool;
}

/// Text recognizer: hand it the detected crops, get one [`RecognizedText`] per
/// crop (in the same order). Single-threaded by contract.
pub trait TextRecognizer: Send + std::fmt::Debug {
    fn recognize(&self, crops: &[&DynamicImage]) -> OcrResult<Vec<RecognizedText>>;
    fn is_loaded(&self) -> bool;
}

/// Zip detected crops with their recognized text into `OcrTextLine`s,
/// re-attaching each crop's bbox. Callers with owned results inside this
/// crate use the same join without cloning strings.
#[must_use]
pub fn lines_from(crops: &[DetectedCrop], texts: &[RecognizedText]) -> Vec<OcrTextLine> {
    join_crops(crops, texts.iter().cloned())
}

pub(crate) fn join_crops(
    crops: &[DetectedCrop],
    texts: impl IntoIterator<Item = RecognizedText>,
) -> Vec<OcrTextLine> {
    crops
        .iter()
        .zip(texts)
        .map(|(c, r)| OcrTextLine {
            text: r.text,
            // Set by the speaker-prefix strip in `filter_lines_by_gates`, which
            // runs downstream of this join.
            text_unstripped: None,
            confidence: r.confidence,
            bbox: Some(c.bbox),
        })
        .collect()
}

#[cfg(feature = "mnn")]
/// File whose presence marks a directory as an OCR model set. The tuning is in
/// Rust (`gr_ocr_engine::manifest`), so a set is just the weights and charset.
pub const MODEL_PROBE_FILE: &str = gr_ocr_engine::DET_FILE;

#[cfg(feature = "mnn")]
/// Whether `dir` holds a model set this engine can load.
#[must_use]
pub fn is_model_dir(dir: &Path) -> bool {
    dir.join(MODEL_PROBE_FILE).is_file()
}

#[cfg(feature = "mnn")]
/// Worker threads for MNN.
///
/// Fixed rather than derived from the host's core count.
///
/// **Before changing this, measure.** `gr-ocr-engine/AGENTS.md` records that
/// latency and RSS are *bimodal* in this number rather than monotonic — on the
/// 8-core x86 reference box, 5/7/8/10/16 landed in a fast, small regime and
/// 2/4/6/12 in a slow, large one, reproducibly. A value that looks like a
/// conservative choice is not necessarily one.
#[must_use]
pub fn default_thread_count() -> u32 {
    4
}

#[cfg(feature = "mnn")]
fn map_err(error: gr_ocr_engine::EngineError) -> OcrError {
    use gr_ocr_engine::EngineError as E;
    match error {
        E::Manifest(what) | E::Charset(what) | E::ModelLoad(what) => {
            OcrError::ModelLoadFailed(what)
        }
        other => OcrError::InferenceFailed(other.to_string()),
    }
}

#[cfg(feature = "mnn")]
/// MNN runtime knobs. Each model gets its own runtime built from one of these,
/// so the detector and recognizer never share a thread pool budget or a lock.
///
/// The single source of truth for engine config — every model load funnels
/// through here so the only reachable backend is CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineOptions {
    /// MNN worker threads.
    pub thread_count: u32,
    /// Arithmetic precision. `Low` is fp16 where the CPU supports it.
    pub precision: Precision,
}

#[cfg(feature = "mnn")]
impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            thread_count: default_thread_count(),
            precision: Precision::Low,
        }
    }
}

#[cfg(feature = "mnn")]
impl EngineOptions {
    fn runtime(self) -> RuntimeConfig {
        RuntimeConfig::default()
            .with_threads(self.thread_count)
            .with_precision(self.precision)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High)
    }

    fn factory(self) -> OcrResult<MnnBackendFactory> {
        MnnBackendFactory::new(self.runtime()).map_err(map_err)
    }
}

#[cfg(feature = "mnn")]
fn load_manifest(models_dir: &Path) -> OcrResult<ModelManifest> {
    ModelManifest::for_dir(models_dir).map_err(map_err)
}

#[cfg(feature = "mnn")]
/// [`TextDetector`] over `gr-ocr-engine`. Owns the detection model and nothing
/// else — no recognition weights, no charset.
pub struct GrDetector {
    det: Mutex<Detector>,
}

#[cfg(feature = "mnn")]
impl GrDetector {
    /// Loads `det` from `models_dir` with production defaults.
    ///
    /// # Errors
    /// Returns [`OcrError::ModelLoadFailed`] if the manifest or model cannot be
    /// loaded.
    pub fn load(models_dir: &Path) -> OcrResult<Self> {
        Self::load_with_options(models_dir, EngineOptions::default())
    }

    /// Loads `det` with explicit runtime options. Used by the benchmark sweep;
    /// production goes through [`GrDetector::load`].
    ///
    /// # Errors
    /// As [`GrDetector::load`].
    pub fn load_with_options(models_dir: &Path, options: EngineOptions) -> OcrResult<Self> {
        let manifest = load_manifest(models_dir)?;
        let det = Detector::load(&manifest, &options.factory()?).map_err(map_err)?;
        info!(
            dir = %models_dir.display(),
            model = gr_ocr_engine::DET_FILE,
            threads = options.thread_count,
            "OCR detector loaded"
        );
        Ok(Self {
            det: Mutex::new(det),
        })
    }

    /// Replaces the detection parameters in place, without reloading the model.
    ///
    /// Everything except `EngineOptions` is live: thresholds, unclip ratio, and
    /// input geometry all take effect on the next frame. Changing thread count
    /// or precision requires a reload.
    pub fn set_spec(&self, spec: gr_ocr_engine::DetSpec) {
        self.det.lock().set_spec(spec);
    }

    /// The detection parameters currently in force.
    #[must_use]
    pub fn spec(&self) -> gr_ocr_engine::DetSpec {
        self.det.lock().spec().clone()
    }
}

#[cfg(feature = "mnn")]
impl TextDetector for GrDetector {
    fn detect(&self, img: &DynamicImage) -> OcrResult<Vec<DetectedCrop>> {
        let detected = self.det.lock().detect_and_crop(img).map_err(map_err)?;
        Ok(detected
            .into_iter()
            .map(|(b, image)| DetectedCrop {
                image,
                bbox: b.bounds(),
            })
            .collect())
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

#[cfg(feature = "mnn")]
impl std::fmt::Debug for GrDetector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrDetector").finish_non_exhaustive()
    }
}

#[cfg(feature = "mnn")]
/// [`TextRecognizer`] over `gr-ocr-engine`. Owns the recognition model and
/// charset and nothing else — no detection weights.
pub struct GrRecognizer {
    rec: Mutex<Recognizer>,
}

#[cfg(feature = "mnn")]
impl GrRecognizer {
    /// Loads `rec` + the charset from `models_dir` with production defaults.
    ///
    /// # Errors
    /// Returns [`OcrError::ModelLoadFailed`] if the manifest, charset, or model
    /// cannot be loaded.
    pub fn load(models_dir: &Path) -> OcrResult<Self> {
        Self::load_with_options(models_dir, EngineOptions::default())
    }

    /// Loads `rec` with explicit runtime options. Used by the benchmark sweep.
    ///
    /// # Errors
    /// As [`GrRecognizer::load`].
    pub fn load_with_options(models_dir: &Path, options: EngineOptions) -> OcrResult<Self> {
        let manifest = load_manifest(models_dir)?;
        let rec = Recognizer::load(&manifest, &options.factory()?).map_err(map_err)?;
        info!(
            dir = %models_dir.display(),
            model = gr_ocr_engine::REC_FILE,
            labels = rec.charset().len(),
            threads = options.thread_count,
            "OCR recognizer loaded"
        );
        Ok(Self {
            rec: Mutex::new(rec),
        })
    }

    /// Replaces the recognition parameters in place, without reloading.
    ///
    /// Bucket tables and input height are live; the session pool absorbs new
    /// shapes on first use.
    pub fn set_spec(&self, spec: gr_ocr_engine::RecSpec) {
        self.rec.lock().set_spec(spec);
    }

    /// The recognition parameters currently in force.
    #[must_use]
    pub fn spec(&self) -> gr_ocr_engine::RecSpec {
        self.rec.lock().spec().clone()
    }

    /// Number of CTC labels, including blank and any appended space.
    #[must_use]
    pub fn label_count(&self) -> usize {
        self.rec.lock().charset().len()
    }
}

#[cfg(feature = "mnn")]
impl TextRecognizer for GrRecognizer {
    fn recognize(&self, crops: &[&DynamicImage]) -> OcrResult<Vec<RecognizedText>> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }
        let lines = self.rec.lock().recognize(crops).map_err(map_err)?;
        Ok(lines
            .into_iter()
            .map(|l| RecognizedText {
                text: l.text,
                confidence: l.confidence,
            })
            .collect())
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

#[cfg(feature = "mnn")]
impl std::fmt::Debug for GrRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrRecognizer").finish_non_exhaustive()
    }
}

#[cfg(feature = "mnn")]
#[cfg(test)]
mod tests {
    use super::*;

    fn models_dir() -> Option<std::path::PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/ocr-models");
        is_model_dir(&dir).then_some(dir)
    }

    #[test]
    fn a_directory_without_a_manifest_is_not_a_model_dir() {
        assert!(!is_model_dir(Path::new("definitely-not-here")));
    }

    #[test]
    fn loading_a_missing_model_set_reports_a_load_failure() {
        let missing = Path::new("definitely-not-here");
        assert!(matches!(
            GrDetector::load(missing),
            Err(OcrError::ModelLoadFailed(_))
        ));
        assert!(matches!(
            GrRecognizer::load(missing),
            Err(OcrError::ModelLoadFailed(_))
        ));
    }

    #[test]
    fn thread_count_is_positive() {
        assert!(default_thread_count() >= 1);
    }

    #[test]
    fn the_detector_loads_without_the_recognizer() {
        let Some(dir) = models_dir() else {
            eprintln!("skipping: no resources/ocr-models");
            return;
        };
        // The point of the split: this must not touch rec.mnn or keys.txt.
        let det = GrDetector::load(&dir).expect("detector loads on its own");
        assert!(det.is_loaded());
        assert!(det.spec().limit_side_len > 0);
    }

    #[test]
    fn the_recognizer_loads_without_the_detector() {
        let Some(dir) = models_dir() else {
            eprintln!("skipping: no resources/ocr-models");
            return;
        };
        let rec = GrRecognizer::load(&dir).expect("recognizer loads on its own");
        assert!(rec.is_loaded());
        // The shipped Polish/English set has 142 entries plus blank and space.
        assert_eq!(rec.label_count(), 144);
    }

    #[test]
    fn the_two_halves_read_a_real_frame_end_to_end() {
        let Some(dir) = models_dir() else {
            eprintln!("skipping: no resources/ocr-models");
            return;
        };
        let detector = GrDetector::load(&dir).expect("detector loads");
        let recognizer = GrRecognizer::load(&dir).expect("recognizer loads");

        let frame = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks/gta3de/1.png");
        let img = image::open(&frame).expect("frame decodes");
        let (w, h) = (img.width() as f32, img.height() as f32);
        let roi = img.crop_imm(
            (0.212_224_1 * w) as u32,
            (0.793_518_8 * h) as u32,
            (0.575_551_8 * w) as u32,
            (0.206_481_2 * h) as u32,
        );
        let roi = DynamicImage::ImageLuma8(roi.to_luma8());

        let crops = detector.detect(&roi).expect("detects");
        assert!(!crops.is_empty(), "should find subtitle text");

        let refs: Vec<&DynamicImage> = crops.iter().map(|c| &c.image).collect();
        let texts = recognizer.recognize(&refs).expect("recognizes");
        assert_eq!(texts.len(), crops.len());

        let joined = lines_from(&crops, &texts)
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains("limuzynę"),
            "expected the Polish ground truth, got: {joined}"
        );
    }

    #[test]
    fn detection_thresholds_are_live_without_a_reload() {
        let Some(dir) = models_dir() else {
            eprintln!("skipping: no resources/ocr-models");
            return;
        };
        let detector = GrDetector::load(&dir).expect("detector loads");
        let frame = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks/gta3de/1.png");
        let img = image::open(&frame).expect("frame decodes");
        let (w, h) = (img.width() as f32, img.height() as f32);
        let roi = DynamicImage::ImageLuma8(
            img.crop_imm(
                (0.212_224_1 * w) as u32,
                (0.793_518_8 * h) as u32,
                (0.575_551_8 * w) as u32,
                (0.206_481_2 * h) as u32,
            )
            .to_luma8(),
        );

        assert!(!detector.detect(&roi).expect("detects").is_empty());

        // An unreachable score floor must empty the result — proving box scores
        // are real measurements, not the constant 1.0 the old engine returned.
        let mut strict = detector.spec();
        strict.box_thresh = 0.999;
        detector.set_spec(strict);
        assert!(detector.detect(&roi).expect("detects").is_empty());
    }
}

#[cfg(test)]
mod lines_from_tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn lines_from_zips_bbox_and_text() {
        let crops = vec![DetectedCrop {
            image: DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]))),
            bbox: [1.0, 2.0, 3.0, 4.0],
        }];
        let texts = vec![RecognizedText {
            text: "hi".into(),
            confidence: 0.8,
        }];
        let lines = lines_from(&crops, &texts);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "hi");
        assert_eq!(lines[0].bbox, Some([1.0, 2.0, 3.0, 4.0]));
        let original = texts[0].text.as_ptr();
        let owned = join_crops(&crops, texts);
        assert_eq!(owned[0].text.as_ptr(), original);
        assert_eq!(owned[0].bbox, lines[0].bbox);
        assert_eq!(owned[0].confidence, lines[0].confidence);
    }
}
