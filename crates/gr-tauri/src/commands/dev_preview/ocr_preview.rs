//! `dev_ocr_preview` — the live-OCR preview that runs the production
//! pipeline (Stages 1–8) on a real ROI capture. Wires the shared detector +
//! recognizer singletons (Tauri-managed state, the same instances the live
//! provider uses) into the cached [`OcrPipeline`] via thin proxies.
//!
//! Performance: the [`OcrPipeline`] is obtained from a process-global
//! [`PipelineCache`] keyed by `(preset_id, roi_name, settings_fingerprint)`,
//! so per-ROI FSM + emission state survives across continuous-mode ticks.
//! The models load at most once — the proxies delegate to the shared slots.

use std::sync::LazyLock;

use gr_core::{CaptureTarget, OcrSettings, Preset, PresetId};
use gr_db::Database;
use gr_ocr::{
    DetectedCrop, OcrError, OcrPipeline, PipelineCache, PipelineKey, PipelineSettings,
    PreviewImages, RecognizedText, SharedDetector, SharedRecognizer, TextDetector, TextRecognizer,
};
use image::DynamicImage;
use tauri::State;

use crate::commands::dev_preview::capture::build_capture;
use crate::commands::dev_preview::encoding::encode_base64_png;
use crate::commands::dev_preview::engine::{ensure_loaded, resolve_models_dir};
use crate::commands::dev_preview::types::{
    map_ocr_error, DevError, PreviewLine, PreviewResult, SignalDiagnostics,
};
use crate::session_events::SharedSession;

/// Process-global pipeline cache. Reused across continuous-mode ticks.
static DEV_PIPELINE_CACHE: LazyLock<PipelineCache> = LazyLock::new(PipelineCache::new);

/// Proxy over the shared detector singleton. Lazy-loads the models on first
/// use (into the shared slots) and delegates. Cheap to clone.
#[derive(Debug)]
struct DetectorProxy {
    detector: SharedDetector,
    recognizer: SharedRecognizer,
    app: tauri::AppHandle,
}

impl TextDetector for DetectorProxy {
    fn detect(&self, img: &DynamicImage) -> Result<Vec<DetectedCrop>, OcrError> {
        let dir = resolve_models_dir(&self.app).ok_or(OcrError::EngineNotLoaded)?;
        ensure_loaded(&self.detector, &self.recognizer, &dir)?;
        let guard = self.detector.lock();
        guard.as_ref().ok_or(OcrError::EngineNotLoaded)?.detect(img)
    }

    fn is_loaded(&self) -> bool {
        self.detector.lock().as_ref().is_some_and(|d| d.is_loaded())
    }
}

/// Proxy over the shared recognizer singleton. See [`DetectorProxy`].
#[derive(Debug)]
struct RecognizerProxy {
    detector: SharedDetector,
    recognizer: SharedRecognizer,
    app: tauri::AppHandle,
}

impl TextRecognizer for RecognizerProxy {
    fn recognize(&self, crops: &[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError> {
        let dir = resolve_models_dir(&self.app).ok_or(OcrError::EngineNotLoaded)?;
        ensure_loaded(&self.detector, &self.recognizer, &dir)?;
        let guard = self.recognizer.lock();
        guard
            .as_ref()
            .ok_or(OcrError::EngineNotLoaded)?
            .recognize(crops)
    }

    fn is_loaded(&self) -> bool {
        self.recognizer
            .lock()
            .as_ref()
            .is_some_and(|r| r.is_loaded())
    }
}

/// One-shot preview of the OCR pipeline. Takes the in-editor preset body
/// directly (presets are no longer stored in a table — they live inside voice
/// packs), captures the ROI region, runs `OcrPipeline::recognize_one_with_timings`
/// inside `spawn_blocking`, and returns the recognised lines + per-stage timings.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(
    skip(db, session, detector, recognizer, app, settings, preset, roi_name),
    fields(roi_name = tracing::field::Empty)
)]
#[allow(clippy::too_many_arguments)] // Tauri command: args are injected State + request params.
pub async fn dev_ocr_preview(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    session: State<'_, SharedSession>,
    detector: State<'_, SharedDetector>,
    recognizer: State<'_, SharedRecognizer>,
    preset: Preset,
    // `preset.json` no longer carries an id (dropped along with `name` — both
    // were redundant with the voice pack manifest); the frontend hands us a
    // stable id generated once per loaded editor session instead, purely so
    // the pipeline cache below can recognize repeated ticks against the same
    // in-editor preset.
    preset_id: PresetId,
    roi_name: String,
    settings: OcrSettings,
    capture_target: CaptureTarget,
) -> Result<PreviewResult, DevError> {
    let _ = &db;
    {
        let guard = session.lock().await;
        if let Some(game) = guard.as_ref() {
            if matches!(game.session.status(), gr_core::SessionStatus::Listening) {
                return Err(DevError::SessionActive);
            }
        }
    }

    let roi = preset
        .rois
        .iter()
        .find(|r| r.name == roi_name)
        .cloned()
        .ok_or_else(|| DevError::RoiNotFound {
            preset_id: preset_id.clone(),
            name: roi_name.clone(),
        })?;

    let app_clone = app.clone();
    let detector = detector.inner().clone();
    let recognizer = recognizer.inner().clone();
    tokio::task::spawn_blocking(move || {
        run_preview(
            &app_clone,
            &detector,
            &recognizer,
            roi,
            settings,
            preset_id,
            capture_target,
        )
    })
    .await
    .map_err(|e| DevError::PipelineFailed(format!("join failed: {e}")))?
}

/// Release the OCR resources held for the dev preview: the shared MNN
/// detector + recognizer (whose session arenas — not the ~15 MB weights —
/// dominate resident memory, growing to the largest input shape seen and
/// never shrinking until the engine is destroyed) and the preview pipeline
/// cache. Called by the frontend when a preview page is left. No-op while a
/// session is active, since the live provider is using the same slots; the
/// models reload lazily on the next preview tick or session start.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(session, detector, recognizer))]
pub async fn dev_release_ocr_resources(
    session: State<'_, SharedSession>,
    detector: State<'_, SharedDetector>,
    recognizer: State<'_, SharedRecognizer>,
) -> Result<(), String> {
    if session.lock().await.is_some() {
        return Ok(());
    }
    *detector.lock() = None;
    *recognizer.lock() = None;
    DEV_PIPELINE_CACHE.clear();
    // Return freed Rust-side pages to the OS promptly. MNN's C++ arena is not
    // managed by mimalloc — dropping the models above is what frees it.
    #[allow(unsafe_code)]
    unsafe {
        libmimalloc_sys::mi_collect(true)
    };
    crate::mem_diag::log_memory("dev_preview:released");
    Ok(())
}

fn run_preview(
    app: &tauri::AppHandle,
    detector: &SharedDetector,
    recognizer: &SharedRecognizer,
    roi: gr_core::RoiPreset,
    settings: OcrSettings,
    preset_id: PresetId,
    capture_target: CaptureTarget,
) -> Result<PreviewResult, DevError> {
    let capture = build_capture()?;
    let capture_start = std::time::Instant::now();
    let info = capture
        .target_info(&capture_target)
        .map_err(map_ocr_error)?;
    let crop = capture
        .capture_target_regions(&info, &[roi.spec()])
        .map_err(map_ocr_error)?
        .into_iter()
        .next()
        .ok_or_else(|| DevError::CaptureFailed("empty ROI batch".to_owned()))?;
    let sdr_colors = capture.sdr_colors(&info);
    let capture_ms = capture_start.elapsed().as_secs_f64() * 1_000.0;

    // Prune cache entries outside the active preset/ROI/settings so
    // continuous-mode preview runs and settings tweaks can't grow the cache
    // without bound.
    DEV_PIPELINE_CACHE.retain_preset(&preset_id, std::slice::from_ref(&roi.name), &settings);

    let pipeline_arc = DEV_PIPELINE_CACHE.get_or_create(
        PipelineKey::from(preset_id, roi.name.clone(), &settings),
        || {
            let det_proxy = DetectorProxy {
                detector: detector.clone(),
                recognizer: recognizer.clone(),
                app: app.clone(),
            };
            let rec_proxy = RecognizerProxy {
                detector: detector.clone(),
                recognizer: recognizer.clone(),
                app: app.clone(),
            };
            OcrPipeline::new(
                Box::new(det_proxy),
                Box::new(rec_proxy),
                PipelineSettings::from_ocr_settings(&settings),
            )
        },
    );

    let mut images = PreviewImages::default();
    let mut pipeline = pipeline_arc.lock();
    let mut outcome = pipeline
        .recognize_capture(&roi, &crop, sdr_colors.as_ref(), Some(&mut images))
        .map_err(map_ocr_error)?;
    drop(pipeline);

    // Fold capture into the timings so `total_ms` matches the sum of every
    // row the panel renders (capture happens before the pipeline is entered).
    outcome.timings.capture_ms = capture_ms;
    outcome.timings.total_ms += capture_ms;

    // Encode the intermediate images for the preview panel. The raw capture is
    // always available; preprocessed / det crops depend on how far the frame
    // got before a gate dropped it.
    let captured_png = encode_base64_png(&crop)?;
    let preprocessed_png = images
        .preprocessed
        .as_ref()
        .map(encode_base64_png)
        .transpose()?;
    let det_crop_pngs = images
        .det_crops
        .iter()
        .map(encode_base64_png)
        .collect::<Result<Vec<_>, _>>()?;

    // One entry per emission: a joined-mode ROI publishes at most one, while a
    // multi-line ROI can publish several new utterances from the same frame.
    let recognized: Vec<PreviewLine> = outcome
        .lines
        .into_iter()
        .map(|l| PreviewLine {
            text: l.text,
            confidence: l.confidence,
            bbox: l.bbox,
            appearance: None,
        })
        .collect();

    let recognized_raw: Vec<PreviewLine> = outcome
        .recognized_raw
        .into_iter()
        .map(|l| PreviewLine {
            text: l.text,
            confidence: l.confidence,
            bbox: l.bbox,
            appearance: None,
        })
        .collect();

    Ok(PreviewResult {
        recognized,
        recognized_raw,
        rejected_text: outcome.rejected_text,
        rejected_confidence: outcome.rejected_confidence,
        rejected_reason: outcome.rejected_reason,
        capture_ms,
        total_ms: outcome.timings.total_ms,
        // `timings` carries the sync-pipeline stage costs. Its session-pump
        // fields (`fuzzy_ms`, `clip_read_ms`, `engine_play_ms`, `e2e_ms`) stay
        // `0.0` here — the dev preview does not run fuzzy matching or playback.
        timings: outcome.timings,
        captured_png,
        preprocessed_png,
        det_crop_pngs,
        diagnostics: outcome.diagnostics,
        signal_diagnostics: outcome
            .signal_evaluation
            .as_ref()
            .map(SignalDiagnostics::from),
        signal_pixel_counts: outcome
            .signal_evaluation
            .map(|evaluation| evaluation.per_signal)
            .unwrap_or_default(),
    })
}
