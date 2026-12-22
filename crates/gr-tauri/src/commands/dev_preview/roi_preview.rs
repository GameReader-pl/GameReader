//! `dev_roi_preview_from_image` — ROI-tweak visual + optional OCR path used
//! by the Preset Creator workbench. Stages mirror
//! `gr-ocr::pipeline::recognize_one_with_timings` (signal → preprocess →
//! compose `after_png` → optional OCR).

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gr_core::{OcrSettings, RoiPreset, SignalCombinator};
use gr_ocr::{signal_mask, OcrTextLine, SharedDetector, SharedRecognizer};
use tauri::State;

use crate::commands::dev_preview::capture::{capture_for_target, capture_primary_png};
use crate::commands::dev_preview::encoding::{encode_base64_png, encode_png_bytes};
use crate::commands::dev_preview::engine::{resolve_models_dir, run_ocr};
use crate::commands::dev_preview::line_appearance;
use crate::commands::dev_preview::pipeline_runner::{
    apply_gates, compose_overlay, crop_roi, preprocess_roi,
};
use crate::commands::dev_preview::types::{DevError, RoiPreviewResult, SignalDiagnostics};
use crate::session_events::SharedSession;

/// Force freed full-monitor capture/encode buffers back to the OS now, rather
/// than waiting for mimalloc's background purge — same rationale as
/// `stop_session` and `capture_target_thumbnails`'s `mi_collect(true)`, so a
/// preset-editor capture doesn't leave a lingering full-monitor-sized spike.
fn reclaim_after_capture() {
    #[allow(unsafe_code)]
    unsafe {
        libmimalloc_sys::mi_collect(true)
    };
}

/// Capture the primary monitor once and return as a base64 PNG.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn dev_capture_frame() -> Result<String, String> {
    let png = tokio::task::spawn_blocking(capture_primary_png)
        .await
        .map_err(|e| format!("dev_capture_frame: blocking join failed: {e}"))?
        .map_err(|e| e.to_string())?;
    reclaim_after_capture();
    Ok(BASE64.encode(png))
}

/// Capture a single [`gr_core::CaptureTarget`] and return as a base64 PNG.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn dev_capture_frame_for(target: gr_core::CaptureTarget) -> Result<String, String> {
    let png = tokio::task::spawn_blocking(move || capture_for_target(&target))
        .await
        .map_err(|e| format!("dev_capture_frame_for: blocking join failed: {e}"))?
        .map_err(|e| e.to_string())?;
    reclaim_after_capture();
    Ok(BASE64.encode(png))
}

/// Read an image file from disk and return as a base64 PNG.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn dev_load_image_file(path: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("read failed: {e}"))?;
        let img = image::load_from_memory(&bytes).map_err(|e| format!("decode failed: {e}"))?;
        encode_base64_png(&img).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("dev_load_image_file: blocking join failed: {e}"))?
}

/// One-shot ROI preview from a base64 image. Stages mirror the production
/// pipeline order:
/// 1. Signal-mask (Stage 1)
/// 2. Preprocessing (Stage 2)
/// 3. Compose `after_png`
/// 4. (Optional) OCR → apply gates → return lines
#[tauri::command]
#[specta::specta]
#[tracing::instrument(
    skip(app, session, detector, recognizer, image_b64, roi, settings),
    fields(roi_name = tracing::field::Empty)
)]
#[allow(clippy::too_many_arguments)] // Tauri command: args are injected State + request params.
pub async fn dev_roi_preview_from_image(
    app: tauri::AppHandle,
    session: State<'_, SharedSession>,
    detector: State<'_, SharedDetector>,
    recognizer: State<'_, SharedRecognizer>,
    image_b64: String,
    roi: RoiPreset,
    settings: OcrSettings,
    with_ocr: bool,
    // When `Some(n)`, run only the first `n` preprocessing steps — lets the
    // workbench preview the intermediate image after any given pipeline step.
    // `None` runs the full pipeline.
    preview_up_to: Option<u32>,
) -> Result<RoiPreviewResult, DevError> {
    // Active-session gate.
    {
        let guard = session.lock().await;
        if let Some(game) = guard.as_ref() {
            if matches!(game.session.status(), gr_core::SessionStatus::Listening) {
                return Err(DevError::SessionActive);
            }
        }
    }

    let models_dir = resolve_models_dir(&app);
    let detector = detector.inner().clone();
    let recognizer = recognizer.inner().clone();
    tokio::task::spawn_blocking(move || {
        run_roi_preview_from_image(
            image_b64,
            roi,
            settings,
            &detector,
            &recognizer,
            models_dir,
            with_ocr,
            preview_up_to,
        )
    })
    .await
    .map_err(|e| DevError::PipelineFailed(format!("join failed: {e}")))?
}

#[allow(clippy::too_many_arguments)]
fn run_roi_preview_from_image(
    image_b64: String,
    roi: RoiPreset,
    settings: OcrSettings,
    detector: &SharedDetector,
    recognizer: &SharedRecognizer,
    models_dir: Option<std::path::PathBuf>,
    with_ocr: bool,
    preview_up_to: Option<u32>,
) -> Result<RoiPreviewResult, DevError> {
    let raw_bytes = BASE64
        .decode(&image_b64)
        .map_err(|e| DevError::CaptureFailed(format!("base64 decode: {e}")))?;
    let img = image::load_from_memory(&raw_bytes)
        .map_err(|e| DevError::CaptureFailed(format!("image decode: {e}")))?;

    // Intermediate-step preview: keep only the first `n` preprocessing steps.
    let mut roi = roi;
    if let Some(n) = preview_up_to {
        roi.preprocessing.truncate(n as usize);
    }

    let spec = roi.spec();
    let crop = crop_roi(&img, &spec)?;

    // One full scan serves the per-row badges, the legacy single count and
    // the verdict; the editor shows the floor/ceiling/exclusion figures too.
    let evaluation = roi
        .signal_detection
        .as_ref()
        .map(|cfg| (cfg, signal_mask::evaluate(&crop, cfg)));
    let signal_diagnostics = evaluation
        .as_ref()
        .map(|(_, evaluation)| SignalDiagnostics::from(evaluation));
    let (signal_pixel_count, signal_pixel_counts) = match &evaluation {
        Some((cfg, evaluation)) => {
            let matched = match cfg.combinator {
                SignalCombinator::Any => evaluation.union,
                SignalCombinator::All => evaluation.per_signal.iter().copied().min().unwrap_or(0),
            };
            (matched, evaluation.per_signal.clone())
        }
        None => (0, Vec::new()),
    };
    if let Some((_, evaluation)) = &evaluation {
        if !evaluation.verdict.is_pass() {
            tracing::info!(
                roi = %roi.name,
                signal_blocked = true,
                matched = signal_pixel_count,
                floor = evaluation.floor,
                verdict = ?evaluation.verdict,
                "dev preview"
            );
            return Ok(RoiPreviewResult {
                after_png: None,
                recognized: Vec::new(),
                rejected_text: Some("signal-mask dropped".to_string()),
                rejected_confidence: None,
                // Not a per-line gate — the frame never reached OCR.
                rejected_reason: None,
                ocr_error: None,
                signal_blocked: true,
                signal_pixel_count,
                signal_pixel_counts,
                signal_diagnostics,
                appearance_rejected: Vec::new(),
            });
        }
    }

    let prepared = preprocess_roi(&crop, &roi)?;
    debug_assert!(
        prepared.as_bytes().len() <= crop.as_bytes().len() * 4,
        "preprocessed ROI must not exceed 4× raw crop"
    );
    let after_png = compose_overlay(&img, &spec, &prepared)?;

    let (
        recognized,
        ocr_error,
        rejected_text,
        rejected_confidence,
        rejected_reason,
        appearance_rejected,
    ) = if with_ocr {
        debug_assert!(
            prepared.as_bytes().len() <= crop.as_bytes().len() * 4,
            "preprocessed ROI must not exceed 4× raw crop"
        );
        let (raw_lines, _det_ms, _rec_ms, ocr_error) =
            run_ocr(&prepared, detector, recognizer, models_dir.as_deref());
        let raw_lines: Vec<OcrTextLine> = raw_lines;
        // The live path drops these before recognition; the preview reads
        // them anyway so the editor can show what was removed and why.
        let (raw_lines, appearance_rejected) =
            line_appearance::split_lines(raw_lines, &crop, &prepared, &roi);
        // Bboxes come back in `prepared`'s pixel space — hand the gates that
        // same width so ratio-based bands resolve correctly.
        let (mut recognized, rejected) = apply_gates(raw_lines, &settings, &roi, prepared.width());
        line_appearance::attach_measurements(&mut recognized, &crop, &prepared);
        let report = recognized.is_empty() && ocr_error.is_none();
        // A gate rejection names the gate; otherwise a frame emptied by the
        // appearance check reports its first removed line.
        let first_appearance = appearance_rejected.first().map(|r| {
            (
                r.line.text.clone(),
                r.line.confidence,
                gr_ocr::RejectReason::LineAppearance,
            )
        });
        let reported = rejected
            .map(|r| (r.text, r.confidence, r.reason))
            .or(first_appearance)
            .filter(|_| report);
        let rejected_text = reported.as_ref().map(|r| r.0.clone());
        let rejected_confidence = reported.as_ref().map(|r| r.1);
        let rejected_reason = reported.map(|r| r.2);
        (
            recognized,
            ocr_error,
            rejected_text,
            rejected_confidence,
            rejected_reason,
            appearance_rejected,
        )
    } else {
        (Vec::new(), None, None, None, None, Vec::new())
    };

    tracing::info!(
        roi = %roi.name,
        signal_blocked = false,
        signal_pixels = signal_pixel_count,
        with_ocr,
        after_strip = recognized.len(),
        appearance_rejected = appearance_rejected.len(),
        "dev preview"
    );
    Ok(RoiPreviewResult {
        after_png: Some(after_png),
        recognized,
        rejected_text,
        rejected_confidence,
        rejected_reason,
        ocr_error,
        signal_blocked: false,
        signal_pixel_count,
        signal_pixel_counts,
        signal_diagnostics,
        appearance_rejected,
    })
}

/// Helper for callers that want raw PNG bytes (kept for parity with the
/// original `dev_preview.rs` public surface).
#[allow(dead_code)]
pub fn encode_png(img: &image::DynamicImage) -> Result<Vec<u8>, DevError> {
    encode_png_bytes(img)
}
