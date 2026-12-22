//! Wall-clock timings + intermediate images captured by a single sync
//! `recognize_one_with_timings` call. Returned to the dev preview so the
//! operator can see where time goes on a per-frame basis.

use std::time::Instant;

use image::DynamicImage;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::types::OcrTextLine;

/// Wall-clock durations for a single `OcrPipeline::recognize_one_with_timings`
/// call. Returned alongside the emission decision so the dev preview can show
/// per-stage costs. `total_ms` always matches the sum of `capture_ms`,
/// `preprocess_ms`, `phash_ms`, `engine_ms`, `fsm_ms`, `emission_ms`.
/// `engine_ms == ocr_det_ms + ocr_rec_ms` — both forms are exported; the
/// split form lets the dev preview show det vs rec separately.
///
/// `fuzzy_ms`, `clip_read_ms`, `engine_play_ms`, and `e2e_ms` are **session
/// pump** timings, not part of the synchronous OCR pipeline: they cover the
/// post-OCR stages (pack fuzzy-match, clip I/O, `engine.play`, and end-to-end
/// capture→playback). The sync pipeline and the dev preview never run those
/// stages, so they stay `0.0` there and do **not** participate in the
/// `total_ms` sum above. The live session logs them via `debug!("session pump
/// perf", …)` instead of filling this struct.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct PreviewTimings {
    pub capture_ms: f64,
    pub preprocess_ms: f64,
    pub phash_ms: f64,
    pub ocr_det_ms: f64,
    pub ocr_rec_ms: f64,
    pub engine_ms: f64,
    pub fsm_ms: f64,
    pub emission_ms: f64,
    pub total_ms: f64,
    /// Session-pump only (see struct doc); `0.0` in the sync pipeline.
    pub fuzzy_ms: f64,
    /// Session-pump only (see struct doc); `0.0` in the sync pipeline.
    pub clip_read_ms: f64,
    /// Session-pump only (see struct doc); `0.0` in the sync pipeline.
    pub engine_play_ms: f64,
    /// Session-pump only (see struct doc); `0.0` in the sync pipeline.
    pub e2e_ms: f64,
}

/// Intermediate images captured during a preview run, filled progressively as
/// the pipeline advances. The dev preview passes a `&mut` in so it can render
/// each stage even when a later gate drops the frame; production passes `None`
/// and pays no cloning cost. `preprocessed` is the Stage-2 output fed to
/// detection; `det_crops` are the Stage-4a crops handed verbatim to Stage-4b
/// recognition.
#[derive(Debug, Clone, Default)]
pub struct PreviewImages {
    pub preprocessed: Option<DynamicImage>,
    pub det_crops: Vec<DynamicImage>,
}

/// One call's worth of result data. `lines` is non-empty only when the gates
/// decided to emit; otherwise the frame was dropped at one of them
/// (signal-mask / pHash / per-line / emission). When a per-line gate drops
/// every recognized line, `rejected_text` / `rejected_confidence` carry the
/// first such sample for the dev preview to surface.
#[derive(Debug, Clone)]
pub struct RecognizeOutcome {
    /// What the gates decided to publish this frame, in reading order. Empty
    /// when nothing passed; more than one entry only for a multi-line ROI that
    /// saw several new utterances at once. Each entry is **one emission** —
    /// for a multi-line ROI that is a whole run, carrying its joined text, so
    /// the preview shows exactly what the live session would hand the pack.
    pub lines: Vec<OcrTextLine>,
    /// Every line the recognizer produced this frame, *before* the per-line
    /// gates, FSM, and emission/dedup gate. Lets the dev preview show what OCR
    /// actually read even when a downstream gate (dedup, thresholds) drops the
    /// frame. Empty when recognition did not run (signal-mask / pHash / no
    /// detected crops) or recognized nothing.
    pub recognized_raw: Vec<OcrTextLine>,
    pub rejected_text: Option<String>,
    pub rejected_confidence: Option<f32>,
    /// Which per-line gate discarded `rejected_text`.
    pub rejected_reason: Option<crate::RejectReason>,
    /// Which stage decided the frame, and — when preview images were
    /// requested — the verdict on every detected line.
    pub diagnostics: crate::FrameDiagnostics,
    /// The signal mask's full-scan figures. Only filled when preview images
    /// were requested and the ROI configures `signal_detection`.
    pub signal_evaluation: Option<crate::signal_mask::SignalEvaluation>,
    pub timings: PreviewTimings,
}

impl PreviewTimings {
    /// `NoText` / `Unchanged` early exit — only pHash + FSM + emission ran.
    #[must_use]
    pub fn early_exit(phash_ms: f64, fsm_ms: f64, emission_ms: f64, total_start: Instant) -> Self {
        let total_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
        Self {
            phash_ms,
            fsm_ms,
            emission_ms,
            total_ms,
            ..Self::default()
        }
    }

    /// Recognition was skipped — pHash + preprocess + detect + FSM + emission
    /// ran, but no OCR (zero crops or crop-signature match).
    #[must_use]
    pub fn recognition_skipped(
        phash_ms: f64,
        preprocess_ms: f64,
        ocr_det_ms: f64,
        fsm_ms: f64,
        emission_ms: f64,
        total_start: Instant,
    ) -> Self {
        let total_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
        Self {
            phash_ms,
            preprocess_ms,
            ocr_det_ms,
            fsm_ms,
            emission_ms,
            total_ms,
            ..Self::default()
        }
    }

    /// Full path: preprocess → detect → recognize → FSM → emission.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn full(
        preprocess_ms: f64,
        phash_ms: f64,
        ocr_det_ms: f64,
        ocr_rec_ms: f64,
        fsm_ms: f64,
        emission_ms: f64,
        total_ms: f64,
    ) -> Self {
        Self {
            capture_ms: 0.0,
            preprocess_ms,
            phash_ms,
            ocr_det_ms,
            ocr_rec_ms,
            engine_ms: ocr_det_ms + ocr_rec_ms,
            fsm_ms,
            emission_ms,
            total_ms,
            // Session-pump stages — never run inside the sync pipeline.
            fuzzy_ms: 0.0,
            clip_read_ms: 0.0,
            engine_play_ms: 0.0,
            e2e_ms: 0.0,
        }
    }
}
