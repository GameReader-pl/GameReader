//! OCR model loading + dispatch for the dev preview. Loads the shared
//! detector + recognizer singletons (the same ones the live provider uses,
//! via Tauri-managed state) at most once, and runs detect→recognize returning
//! `(lines, det_ms, rec_ms, err)`. Both
//! [`crate::commands::dev_preview::ocr_preview`] and
//! [`crate::commands::dev_preview::roi_preview`] call into here.

#[cfg(feature = "mnn")]
use std::path::Path;
use std::path::PathBuf;
#[cfg(feature = "mnn")]
use std::time::Instant;

#[cfg(feature = "mnn")]
use gr_ocr::lines_from;
use gr_ocr::{OcrTextLine, SharedDetector, SharedRecognizer};
use image::DynamicImage;
use tauri::Manager;

/// Directory name of the bundled model set, and the file that proves it is one.
///
/// A set is a `model.json` manifest plus the weights and charset it names. The
/// manifest is what makes normalization, thresholds, and bucket tables data
/// rather than hardcoded constants, so a directory without one is not a model
/// set this build can load.
const MODEL_SET_DIR: &str = "ocr-models";
const MODEL_SET_PROBE: &str = "det.mnn";

/// Resolve the OCR models directory. Production uses `<resource_dir>/<set>/`;
/// debug builds also check `CARGO_MANIFEST_DIR/../../resources/<set>/`.
pub fn resolve_models_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    if let Ok(rd) = app.path().resource_dir() {
        let dir = rd.join(MODEL_SET_DIR);
        if dir.join(MODEL_SET_PROBE).exists() {
            return Some(dir);
        }
    }
    #[cfg(debug_assertions)]
    {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../resources/{MODEL_SET_DIR}"));
        if dir.join(MODEL_SET_PROBE).exists() {
            return Some(dir);
        }
    }
    None
}

/// Load the detector + recognizer into the shared singleton slots if they are
/// not already loaded. Idempotent — the first caller pays the load cost and
/// every later caller (provider or dev preview) reuses the same instances.
///
/// The two halves are loaded independently and share nothing: separate weights,
/// separate MNN backends, separate runtimes. The detector runs in the
/// pre-inference gate task and the recognizer in the inference task, so neither
/// can block the other.
#[cfg(feature = "mnn")]
pub fn ensure_loaded(
    detector: &SharedDetector,
    recognizer: &SharedRecognizer,
    dir: &Path,
) -> Result<(), gr_ocr::OcrError> {
    {
        let mut guard = detector.lock();
        if guard.as_ref().map(|d| d.is_loaded()) != Some(true) {
            *guard = Some(Box::new(gr_ocr::GrDetector::load(dir)?));
        }
    }
    {
        let mut guard = recognizer.lock();
        if guard.as_ref().map(|r| r.is_loaded()) != Some(true) {
            *guard = Some(Box::new(gr_ocr::GrRecognizer::load(dir)?));
        }
    }
    Ok(())
}

/// Run OCR on a preprocessed image: detect then recognize. Returns
/// `(lines, det_ms, rec_ms, None)` on success and `(empty, .., Some(message))`
/// on failure so callers can surface the error in the UI without aborting.
#[cfg(feature = "mnn")]
pub fn run_ocr(
    img: &DynamicImage,
    detector: &SharedDetector,
    recognizer: &SharedRecognizer,
    models_dir: Option<&Path>,
) -> (Vec<OcrTextLine>, f64, f64, Option<String>) {
    let Some(dir) = models_dir else {
        return (
            Vec::new(),
            0.0,
            0.0,
            Some("OCR engine is not loaded. Build with --features mnn to enable OCR.".into()),
        );
    };
    if let Err(e) = ensure_loaded(detector, recognizer, dir) {
        return (Vec::new(), 0.0, 0.0, Some(e.to_string()));
    }

    // Detection.
    let det_start = Instant::now();
    let crops = {
        let guard = detector.lock();
        match guard.as_ref() {
            Some(d) => d.detect(img),
            None => Err(gr_ocr::OcrError::EngineNotLoaded),
        }
    };
    let det_ms = det_start.elapsed().as_secs_f64() * 1_000.0;
    let crops = match crops {
        Ok(c) => c,
        Err(e) => return (Vec::new(), det_ms, 0.0, Some(e.to_string())),
    };
    if crops.is_empty() {
        return (Vec::new(), det_ms, 0.0, None);
    }

    // Recognition.
    let rec_start = Instant::now();
    let crop_refs: Vec<&DynamicImage> = crops.iter().map(|c| &c.image).collect();
    let texts = {
        let guard = recognizer.lock();
        match guard.as_ref() {
            Some(r) => r.recognize(&crop_refs),
            None => Err(gr_ocr::OcrError::EngineNotLoaded),
        }
    };
    let rec_ms = rec_start.elapsed().as_secs_f64() * 1_000.0;
    let texts = match texts {
        Ok(t) => t,
        Err(e) => return (Vec::new(), det_ms, rec_ms, Some(e.to_string())),
    };

    (lines_from(&crops, &texts), det_ms, rec_ms, None)
}

/// Stub for non-MNN builds. Signature matches the `mnn` variant so callers are
/// feature-agnostic.
#[cfg(not(feature = "mnn"))]
pub fn run_ocr(
    _img: &DynamicImage,
    _detector: &SharedDetector,
    _recognizer: &SharedRecognizer,
    _models_dir: Option<&std::path::Path>,
) -> (Vec<OcrTextLine>, f64, f64, Option<String>) {
    (
        Vec::new(),
        0.0,
        0.0,
        Some("OCR engine is not loaded. Build with --features mnn to enable OCR.".into()),
    )
}
