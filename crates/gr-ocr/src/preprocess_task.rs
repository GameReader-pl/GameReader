//! Preprocess-and-gate task. Runs the shared [`pre_detect_gate`] (signal-mask
//! only) for every captured ROI, preprocesses the survivors, then either holds
//! (cheap ink check) or detects under `spawn_blocking` (detector is
//! single-threaded), applies the crop-signature post-detect gate, and forwards a
//! [`CookedRoiJob`] to the inference task.
//!
//! Every surviving tick sends a [`CookedRoiJob`] (never a silent drop) so the
//! inference-side FSM keeps seeing frames:
//! - no subtitle colour / zero detected crops → [`CookedPayload::NoText`];
//! - hold-gate match (whole ROI unchanged since the last real detection) →
//!   [`CookedPayload::Unchanged`], skipping detection *and* recognition;
//! - crop-signature match (same text over a moving background) →
//!   [`CookedPayload::Unchanged`] (detection ran, recognition skipped);
//! - otherwise → [`CookedPayload::Crops`].
//!
//! The capture tick is unchanged by any of this — see the `gates` module docs on
//! why gating cannot cost a subtitle.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use gr_core::{OcrSettings, RoiPreset};
use parking_lot::Mutex as PlMutex;
use tokio::sync::{mpsc, watch, RwLock};
use tracing::debug;

use crate::frame_diff::SignalProfile;
use crate::gates::{
    hold_gate, post_detect_gate, pre_detect_gate, CaptureCadence, GateStats, PreDetectDecision,
    RoiGateState,
};
use crate::preprocess::Pipeline;
use crate::provider::{CookedPayload, CookedRoiJob, RawRoiJob};
use crate::settings::PipelineSettings;
use crate::stage_perf::{Stage, StagePerf};
use crate::types::OcrError;

#[cfg(test)]
mod tests;

/// Everything the preprocess-and-gate task needs, bundled so the spawn site
/// stays readable.
pub struct PreprocessTaskDeps {
    pub pipelines: Arc<PlMutex<HashMap<String, Arc<Pipeline>>>>,
    pub gate_state: Arc<PlMutex<HashMap<String, RoiGateState>>>,
    pub detector: crate::provider::SharedDetector,
    pub rois: Arc<PlMutex<HashMap<String, Arc<RoiPreset>>>>,
    pub cadence: Arc<CaptureCadence>,
    /// Live settings, re-read per job (as the inference task does) so toggling
    /// the hold gate takes effect without restarting the session.
    pub settings: Arc<RwLock<OcrSettings>>,
    pub cooked_tx: mpsc::Sender<CookedRoiJob>,
    pub shutdown: watch::Sender<bool>,
    pub stats: Arc<GateStats>,
    pub perf: Arc<StagePerf>,
}

pub async fn run_preprocess_task(deps: PreprocessTaskDeps, raw_rx: &mut mpsc::Receiver<RawRoiJob>) {
    let PreprocessTaskDeps {
        pipelines,
        gate_state,
        detector,
        rois,
        cadence,
        settings,
        cooked_tx,
        shutdown,
        stats,
        perf,
    } = deps;
    let mut shutdown_rx = shutdown.subscribe();

    loop {
        tokio::select! {
            Some(raw) = raw_rx.recv() => {
                let RawRoiJob { name, crop, sdr_colors, captured_at, capture_ms } = raw;

                // Per-ROI preset data resolved at activate-time — one map
                // lookup + Arc clone per frame, no preset lock or Vec scan.
                let (roi, roi_count) = {
                    let guard = rois.lock();
                    (guard.get(&name).cloned(), guard.len() as u32)
                };
                let signal_cfg = roi
                    .as_ref()
                    .and_then(|r| r.signal_detection.as_ref())
                    .filter(|c| !c.signals.is_empty());

                let Some(pipeline) = pipelines.lock().get(&name).cloned() else {
                    continue;
                };

                // An HDR capture is tone-mapped for recognition, so its colour
                // rules read a second image with SDR colours.
                let rule_colors = sdr_colors
                    .as_ref()
                    .zip(roi.as_deref())
                    .and_then(|(colors, roi)| colors.rule_colors(&crop, roi));
                let paper_white_nits = rule_colors.as_ref().map(|c| c.paper_white_nits);
                let color_crop = rule_colors.as_ref().map_or(&crop, |c| &c.image);

                // Signal-mask gate (when the ROI configures signal_detection).
                let decision = {
                    let mut states = gate_state.lock();
                    let state = state_for(&mut states, &name);
                    let decision = pre_detect_gate(
                        &name,
                        state,
                        color_crop,
                        signal_cfg,
                        &stats,
                    );
                    if matches!(decision, PreDetectDecision::Proceed)
                        && state.paper_white_nits != paper_white_nits
                    {
                        debug!(
                            roi = %name,
                            ?paper_white_nits,
                            "HDR capture: subtitle colours found at a new paper white"
                        );
                        state.paper_white_nits = paper_white_nits;
                    }
                    decision
                };

                // Adaptive-capture feedback: a frame that reaches detection
                // means "active" (snap to base rate); NoText is a quiet tick.
                match decision {
                    PreDetectDecision::NoText => {
                        cadence.mark_quiet(roi_count, &stats);
                        send_cooked(&cooked_tx, &gate_state, name, captured_at, capture_ms, CookedPayload::NoText, Prepared::SKIPPED);
                        continue;
                    }
                    PreDetectDecision::Proceed => {
                        cadence.mark_active();
                    }
                }

                // Stage 7b gate · hold. Answered on the **raw** crop, because the
                // fingerprint keys on the ROI's subtitle colour and grayscale
                // preprocessing would destroy it — so a held tick skips
                // preprocessing as well as both models. A sub-millisecond scan
                // replaces ~7-15 ms of DB plus ~15-25 ms of CRNN, which is what
                // stops a subtitle held for 5-10 s from costing full price on
                // every tick.
                let hold_max_skips = {
                    let s = settings.read().await;
                    PipelineSettings::from_ocr_settings(&s).hold_max_skips
                };
                let hold_start = std::time::Instant::now();
                let profile = signal_cfg.and_then(|cfg| SignalProfile::new(color_crop, cfg));
                let held = {
                    let mut states = gate_state.lock();
                    let state = state_for(&mut states, &name);
                    hold_gate(state, profile.as_ref(), hold_max_skips, &stats)
                };
                perf.record(Stage::Hold, hold_start.elapsed().as_secs_f64() * 1_000.0);
                if held {
                    send_cooked(
                        &cooked_tx,
                        &gate_state,
                        name,
                        captured_at,
                        capture_ms,
                        CookedPayload::Unchanged,
                        Prepared::SKIPPED,
                    );
                    continue;
                }

                let preprocess_start = std::time::Instant::now();
                // The speaker colour rule and the line-appearance check read
                // the raw capture after detection, so keep it alive only when
                // the ROI has one of them.
                let speaker_color = roi.as_deref().and_then(RoiPreset::speaker_line_color);
                let appearance = roi.as_deref().and_then(RoiPreset::active_line_appearance);
                let needs_raw = roi.as_deref().is_some_and(RoiPreset::needs_raw_colors);
                let (input, color_source) = if needs_raw {
                    (
                        pipeline.input_from(&crop),
                        Some(rule_colors.map_or(crop, |c| c.image)),
                    )
                } else {
                    (crop, None)
                };
                let prepared_img = match pipeline.process(input) {
                    Ok(p) => p,
                    Err(e) => {
                        debug!(error = %e, "preprocess failed");
                        continue;
                    }
                };
                let preprocess_ms = preprocess_start.elapsed().as_secs_f64() * 1_000.0;
                perf.record(Stage::Preprocess, preprocess_ms);
                // Read before the image moves into the detection closure: this
                // is the coordinate space the crop bboxes come back in, and the
                // center-line gate needs it downstream in the inference task.
                let prepared_w = prepared_img.width();
                let prepared_h = prepared_img.height();

                // Stage 8b · detection — single-threaded model under spawn_blocking.
                let detector = Arc::clone(&detector);
                let detect_start = std::time::Instant::now();
                let det_result = tokio::task::spawn_blocking(move || {
                    // Split the wall clock so a large `detect_ms` can be
                    // attributed rather than guessed at. Only the last of the
                    // three is the model's own work: `gr-ocr-mnn`'s run lock
                    // serializes detection against recognition, so the mutex
                    // wait here is however long the other stage was inferring.
                    let lock_start = std::time::Instant::now();
                    let guard = detector.lock();
                    let lock_wait_ms = lock_start.elapsed().as_secs_f64() * 1_000.0;
                    let compute_start = std::time::Instant::now();
                    let out = match guard.as_ref() {
                        Some(d) => d.detect(&prepared_img),
                        None => Err(OcrError::EngineNotLoaded),
                    };
                    let compute_ms = compute_start.elapsed().as_secs_f64() * 1_000.0;
                    (out, lock_wait_ms, compute_ms)
                })
                .await;
                let detect_ms = detect_start.elapsed().as_secs_f64() * 1_000.0;
                perf.record(Stage::Detect, detect_ms);
                let det_result = det_result.map(|(out, lock_wait_ms, compute_ms)| {
                    // Only shout when the stage was mostly *not* computing —
                    // otherwise this is one line per frame for no reason.
                    if detect_ms > compute_ms * 2.0 + 5.0 {
                        debug!(
                            detect_ms,
                            lock_wait_ms,
                            compute_ms,
                            schedule_ms = detect_ms - lock_wait_ms - compute_ms,
                            "detection stalled: detect_ms is mostly wait, not compute"
                        );
                    }
                    out
                });
                let prepared = Prepared {
                    width: prepared_w,
                    preprocess_ms,
                    detect_ms,
                };
                let crops = match det_result {
                    Ok(Ok(crops)) => crops,
                    Ok(Err(e)) => {
                        debug!(error = %e, "detection failed");
                        continue;
                    }
                    Err(e) => {
                        debug!(error = %e, "detection join failed");
                        continue;
                    }
                };
                // Center-line gate, run here rather than after recognition.
                // The predicate only reads the bounding box, which the detector
                // has already produced, so a HUD element sharing the ROI can be
                // discarded before it costs a CRNN pass. `filter_lines_by_gates`
                // still applies the same gate downstream — it is a few float ops
                // and it keeps the dev-preview path identical — but for the live
                // path everything reaching it has already passed.
                let crops = match roi.as_ref().and_then(|r| r.center_line_filter.as_ref()) {
                    Some(filter) => {
                        let (kept, dropped) =
                            crate::center_line_filter::retain_crops(crops, filter, prepared_w);
                        if dropped > 0 {
                            debug!(
                                roi = %name,
                                dropped,
                                kept = kept.len(),
                                "center-line gate dropped crops before recognition"
                            );
                        }
                        kept
                    }
                    None => crops,
                };

                // Line-appearance check: lines that do not look like subtitle
                // text (a licence plate, a sign) go before recognition.
                let crops = match (appearance, color_source.as_ref()) {
                    (Some(rule), Some(raw)) => {
                        let split = crate::line_appearance::split_by_appearance(
                            raw, prepared_w, prepared_h, crops, rule,
                        );
                        if !split.dropped.is_empty() {
                            // TRACE: fires on every changed frame while the
                            // foreign text is on screen.
                            tracing::trace!(
                                roi = %name,
                                dropped = split.dropped.len(),
                                kept = split.kept.len(),
                                misses = ?split.dropped.iter().map(|(_, m)| *m).collect::<Vec<_>>(),
                                "line-appearance check removed non-subtitle text before recognition"
                            );
                        }
                        split.kept
                    }
                    _ => crops,
                };

                // Speaker colour rule: lines drawn in a name colour are labels,
                // not dialogue. Like the center-line gate it runs before
                // recognition, so a dropped name costs no CRNN pass.
                let crops = match (speaker_color, color_source.as_ref()) {
                    (Some(rule), Some(raw)) => {
                        let split = crate::speaker_color::split_by_color(
                            raw, prepared_w, prepared_h, crops, rule,
                        );
                        if !split.dropped.is_empty() || split.trimmed > 0 {
                            // TRACE: fires on every changed frame while a
                            // named subtitle is on screen.
                            tracing::trace!(
                                roi = %name,
                                dropped = split.dropped.len(),
                                trimmed = split.trimmed,
                                kept = split.kept.len(),
                                "speaker colour rule removed label text before recognition"
                            );
                        }
                        split.kept
                    }
                    _ => crops,
                };

                if crops.is_empty() {
                    // Either the detector found no text, or everything it found
                    // sat outside the ROI's bands (or was a speaker label).
                    // All are "no subtitle here".
                    stats.detection_empty.fetch_add(1, Ordering::Relaxed);
                    if let Some(state) = gate_state.lock().get_mut(&name) {
                        state.clear_anchors();
                    }
                    send_cooked(&cooked_tx, &gate_state, name, captured_at, capture_ms, CookedPayload::NoText, prepared);
                    continue;
                }

                // Stage 10 gate · crop signature (shared post_detect_gate):
                // same text over a moving background → skip recognition and
                // replay the cache. Also re-anchors the hold gate, since this is
                // a tick that really ran detection.
                let next_hold = profile.and_then(SignalProfile::into_anchor);
                let sig_unchanged = {
                    let mut states = gate_state.lock();
                    let state = state_for(&mut states, &name);
                    post_detect_gate(state, next_hold, &crops, &stats)
                };
                let payload = if sig_unchanged {
                    CookedPayload::Unchanged
                } else {
                    CookedPayload::Crops(crops)
                };
                send_cooked(&cooked_tx, &gate_state, name, captured_at, capture_ms, payload, prepared);
            }
            _ = shutdown_rx.changed() => break,
        }
    }
}

fn state_for<'map>(
    states: &'map mut HashMap<String, RoiGateState>,
    name: &str,
) -> &'map mut RoiGateState {
    if !states.contains_key(name) {
        states.insert(name.to_owned(), RoiGateState::default());
    }
    states.get_mut(name).expect("ROI state was just ensured")
}

/// What the preprocess + detect stages produced for one tick: the prepared
/// image's width (the bbox coordinate space downstream gates resolve against)
/// and the two stage costs. [`Prepared::SKIPPED`] covers the early exits that
/// never reached preprocessing.
#[derive(Debug, Clone, Copy)]
struct Prepared {
    width: u32,
    preprocess_ms: f64,
    detect_ms: f64,
}

impl Prepared {
    /// Gated out before preprocessing ran — there is no prepared image, so the
    /// width is `0` and the center-line gate treats it as "cannot evaluate".
    const SKIPPED: Self = Self {
        width: 0,
        preprocess_ms: 0.0,
        detect_ms: 0.0,
    };
}

/// Build a [`CookedRoiJob`] from the raw job's identity + decided payload and
/// forward it, logging when the cooked channel is full (`try_send` drops this
/// newest job).
fn send_cooked(
    cooked_tx: &mpsc::Sender<CookedRoiJob>,
    gate_state: &PlMutex<HashMap<String, RoiGateState>>,
    name: String,
    captured_at: Instant,
    capture_ms: f64,
    payload: CookedPayload,
    prepared: Prepared,
) {
    let job = CookedRoiJob {
        name,
        payload,
        prepared_w: prepared.width,
        captured_at,
        capture_ms,
        preprocess_ms: prepared.preprocess_ms,
        detect_ms: prepared.detect_ms,
    };
    if let Err(error) = cooked_tx.try_send(job) {
        let dropped = error.into_inner();
        // An unchanged tick can only replay a reading the consumer received.
        // Retry dropped crops on the next frame, even when its pixels match.
        if matches!(dropped.payload, CookedPayload::Crops(_)) {
            gate_state.lock().remove(&dropped.name);
        }
        debug!(roi = %dropped.name, "preprocess: cooked channel unavailable, dropped frame");
    }
}
