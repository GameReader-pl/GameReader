//! Inference task. Recognizes the detected crops (single-threaded model under
//! `spawn_blocking`), then runs the shared Stage 5–8 tail: speaker-prefix
//! strip + per-line gates, join, then FSM + emission-ring debounce. This is
//! the same logic the dev preview runs, so the two paths can never drift.
//!
//! Per-ROI OCR stage costs from the tick that last actually recognized text,
//! cached so the tick that eventually emits (which may be a later `Unchanged`
//! tick, once the FSM stabilizes) can still report the real costs instead of
//! zeros. A joined ROI additionally tracks the **first** recognizing tick of
//! the current candidate — the anchor for the session's end-to-end latency and,
//! together with that tick's recognition-completion instant, the start of
//! `debounce_ms` — and does not move it when OCR merely re-reads a still-pending
//! candidate. A tracked multi-line run carries the same recognition-tick
//! metadata per visual-line lifetime from the line tracker, so a short
//! confirmation or a pending-short flush reports the stages of the tick that
//! actually recognized the emitted occurrence.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use gr_core::session::DetectionSink;
use gr_core::{round2, DetectedSubtitle, OcrSettings, RoiPreset};
use image::DynamicImage;
use parking_lot::Mutex as PlMutex;
use tokio::sync::{mpsc, watch, RwLock};
use tracing::debug;

use crate::debouncer::SubtitleDebouncer;
use crate::engine::join_crops;
use crate::gates::{CaptureCadence, GateStats, RoiGateState};
use crate::line_filter::{filter_lines_by_gates, join_lines, sort_reading_order};
use crate::provider::{CookedPayload, CookedRoiJob, SharedRecognizer};
use crate::recognition_timing::RecognitionTiming;
use crate::settings::PipelineSettings;
use crate::stage_perf::{Stage, StagePerf};
use crate::types::{OcrError, OcrTextLine};

#[cfg(test)]
mod confirmation_request;
#[cfg(test)]
mod dropout_tests;
#[cfg(test)]
mod timing_regression;

/// What one tick recognized for an ROI, after the per-line gates.
///
/// The lines are kept **unjoined** because the two debounce modes need
/// different views of them: the joined FSM wants one string, while multi-line
/// tracking follows each line on its own. Each line still carries its pre-strip
/// reading when the speaker-prefix strip fired, so the session can resolve the
/// heuristic against the pack instead of inheriting its guess
/// (`gr_core::resolve_speaker_strip`).
///
/// [`Default`] (no lines) is the "no subtitle here" feed that drives the
/// disappear path of both modes.
#[derive(Debug, Default)]
struct Recognized {
    lines: Vec<OcrTextLine>,
}

impl Recognized {
    /// The whole region as one subtitle string — what the joined-mode FSM and
    /// the emission ring compare against.
    fn text(&self) -> String {
        join_lines(&self.lines, |l| l.text.as_str())
    }

    /// The same join over the pre-strip readings, built only when some line was
    /// actually stripped *and* the result differs — so the session pays nothing
    /// on the overwhelmingly common path.
    fn text_unstripped(&self, joined: &str) -> Option<String> {
        self.lines
            .iter()
            .any(|l| l.text_unstripped.is_some())
            .then(|| {
                join_lines(&self.lines, |l| {
                    l.text_unstripped.as_deref().unwrap_or(&l.text)
                })
            })
            .filter(|unstripped| unstripped != joined)
    }

    /// Mean line confidence; `0.0` for the empty feed.
    fn confidence(&self) -> f32 {
        if self.lines.is_empty() {
            return 0.0;
        }
        self.lines.iter().map(|l| l.confidence).sum::<f32>() / self.lines.len() as f32
    }
}

/// `(capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms)` for an
/// emitted `DetectedSubtitle`.
///
/// `timings` is the [`RecognitionTiming`] of the tick that recognized the
/// emitted occurrence — for a joined ROI the first tick of the current FSM
/// candidate, for a tracked run the earliest first-recognition tick among the
/// pending lines it publishes. `None` means this ROI never ran recognition
/// (defensive; an emit always originates from a recognized reading), so every
/// field stays zero.
///
/// `debounce_ms` is the monotonic interval **after that recognition completed**
/// (`recognized_at`) through the provider's emission stamp (`emitted_at`). It
/// therefore starts where the reported stage costs end: it is disjoint from
/// `capture/preprocess/detect/recognize`, not an interval that overlaps them.
/// `captured_at` on the detection remains the occurrence's first-recognition
/// capture, so the session's `e2e_ms` covers the OCR stages **and** this wait.
/// Pulled out as a pure function so the latency math is unit-testable without
/// standing up the inference task's channels/recognizer.
fn emitted_stage_fields(
    timings: Option<RecognitionTiming>,
    emitted_at: Instant,
) -> (f64, f64, f64, f64, f64) {
    let debounce_ms = timings.map_or(0.0, |t| {
        emitted_at
            .saturating_duration_since(t.recognized_at)
            .as_secs_f64()
            * 1000.0
    });
    (
        timings.map_or(0.0, |t| t.capture_ms),
        timings.map_or(0.0, |t| t.preprocess_ms),
        timings.map_or(0.0, |t| t.detect_ms),
        timings.map_or(0.0, |t| t.recognize_ms),
        debounce_ms,
    )
}

#[allow(clippy::too_many_arguments)]
pub async fn run_inference_task(
    recognizer: SharedRecognizer,
    gate_state: Arc<PlMutex<HashMap<String, RoiGateState>>>,
    rois: Arc<PlMutex<HashMap<String, Arc<RoiPreset>>>>,
    settings: Arc<RwLock<OcrSettings>>,
    cooked_rx: &mut mpsc::Receiver<CookedRoiJob>,
    sink: Arc<dyn DetectionSink>,
    shutdown_tx: watch::Sender<bool>,
    stats: Arc<GateStats>,
    perf: Arc<StagePerf>,
    cadence: Arc<CaptureCadence>,
) {
    let mut shutdown_rx = shutdown_tx.subscribe();
    let mut debouncer: Option<SubtitleDebouncer> = None;
    // Last [`Recognized`] per ROI. Replayed for `Unchanged` frames so the FSM
    // keeps Active state alive without re-running OCR; cleared on `NoText`.
    // Bounded by the ROI count.
    let empty = Recognized::default();
    let mut last_rec: HashMap<String, Recognized> = HashMap::new();
    // Timing metadata from the tick that last actually recognized text, kept in
    // lockstep with `last_rec` (see `RecognitionTiming`) so an eventual emit can
    // report real per-stage costs. For a tracked multi-line run these are the
    // per-line lifetimes' own first-recognition packets, not this ROI-wide
    // cache.
    let mut last_stage_timings: HashMap<String, RecognitionTiming> = HashMap::new();
    // First-recognition tick of the joined FSM candidate currently being
    // stabilized, per ROI. Updated when a candidate starts (or a different line
    // replaces the current one) and left alone when OCR re-recognizes the same
    // pending candidate, so `captured_at`, the stage costs and `debounce_ms`
    // all keep describing that same occurrence.
    let mut candidate_timings: HashMap<String, RecognitionTiming> = HashMap::new();

    loop {
        tokio::select! {
            Some(cooked) = cooked_rx.recv() => {
                // Activate-time Arc — one map lookup per frame, no preset scan
                // or RoiPreset deep clone.
                let Some(roi) = rois.lock().get(&cooked.name).cloned() else {
                    continue;
                };

                let settings_snapshot = {
                    let s = settings.read().await;
                    PipelineSettings::from_ocr_settings(&s)
                };
                let debouncer = debouncer.get_or_insert_with(|| {
                    SubtitleDebouncer::new(
                        settings_snapshot.emission_similarity,
                        settings_snapshot.stable_frames,
                        settings_snapshot.is_typewriter(),
                    )
                });

                // Resolve the payload into a [`Recognized`] to feed the FSM.
                // Empty text drives the disappear/`Clear` path; `Unchanged`
                // replays the cache. Fresh readings borrow that same storage.
                let feed: Option<&Recognized> = match cooked.payload {
                    CookedPayload::Unchanged => {
                        // Replay cached recognition; nearly free. In Active state
                        // the FSM returns None and just resets its disappear
                        // counter. No cache yet ⇒ nothing to keep alive, and no
                        // candidate anchor to inherit.
                        let cached = last_rec.get(&cooked.name);
                        if cached.is_none() {
                            last_stage_timings.remove(&cooked.name);
                            candidate_timings.remove(&cooked.name);
                        }
                        cached
                    }
                    CookedPayload::NoText => {
                        last_rec.remove(&cooked.name);
                        last_stage_timings.remove(&cooked.name);
                        candidate_timings.remove(&cooked.name);
                        Some(&empty)
                    }
                    CookedPayload::Crops(crops) => {
                        // Recognition under spawn_blocking to keep the model
                        // single-threaded.
                        let recognizer = Arc::clone(&recognizer);
                        let recognize_start = std::time::Instant::now();
                        let rec_result = tokio::task::spawn_blocking(
                            move || -> (Result<Vec<OcrTextLine>, OcrError>, f64, f64) {
                                // Same three-way split as the detection stage:
                                // mutex wait is however long detection held the
                                // shared MNN run lock, and only `compute_ms` is
                                // recognition's own work.
                                let lock_start = std::time::Instant::now();
                                let guard = recognizer.lock();
                                let lock_wait_ms =
                                    lock_start.elapsed().as_secs_f64() * 1_000.0;
                                let compute_start = std::time::Instant::now();
                                let Some(rec) = guard.as_ref() else {
                                    return (
                                        Err(OcrError::EngineNotLoaded),
                                        lock_wait_ms,
                                        0.0,
                                    );
                                };
                                let crop_refs: Vec<&DynamicImage> =
                                    crops.iter().map(|c| &c.image).collect();
                                let out = rec
                                    .recognize(&crop_refs)
                                    .map(|texts| join_crops(&crops, texts));
                                let compute_ms =
                                    compute_start.elapsed().as_secs_f64() * 1_000.0;
                                (out, lock_wait_ms, compute_ms)
                            },
                        )
                        .await;
                        // Stamped immediately after recognition (and its
                        // blocking-pool join) completed. `debounce_ms` starts
                        // here, which is also where the reported stage costs
                        // end — the two are disjoint.
                        let recognized_at = Instant::now();
                        let recognize_ms = recognize_start.elapsed().as_secs_f64() * 1_000.0;
                        perf.record(Stage::Recognize, recognize_ms);
                        let rec_result = rec_result.map(|(out, lock_wait_ms, compute_ms)| {
                            if recognize_ms > compute_ms * 2.0 + 5.0 {
                                debug!(
                                    recognize_ms,
                                    lock_wait_ms,
                                    compute_ms,
                                    schedule_ms = recognize_ms - lock_wait_ms - compute_ms,
                                    "recognition stalled: recognize_ms is mostly wait, not compute"
                                );
                            }
                            out
                        });

                        let lines = match rec_result {
                            Ok(Ok(lines)) => lines,
                            failure => {
                                // Already queued Unchanged jobs must never confirm an older
                                // reading. Keep the tracker alive through this dropout.
                                gate_state.lock().remove(&cooked.name);
                                last_rec.remove(&cooked.name);
                                last_stage_timings.remove(&cooked.name);
                                candidate_timings.remove(&cooked.name);
                                debug!(roi = %cooked.name, error = ?failure, "recognition failed, invalidated OCR cache");
                                continue;
                            }
                        };
                        tracing::trace!(
                            roi = %cooked.name,
                            ?lines,
                            "OCR lines before filtering and tracking"
                        );
                        // Cache this tick's stage costs (this is the only tick
                        // where all four are simultaneously fresh — `Unchanged`
                        // ticks skip recognition). If the FSM eventually emits,
                        // possibly several `Unchanged` ticks later, it reads
                        // these back instead of the emitting tick's own zeros.
                        // No per-tick log here — only the pump's single per-emit
                        // line reports perf now.
                        last_stage_timings.insert(
                            cooked.name.clone(),
                            RecognitionTiming {
                                captured_at: cooked.captured_at,
                                recognized_at,
                                capture_ms: cooked.capture_ms,
                                preprocess_ms: cooked.preprocess_ms,
                                detect_ms: cooked.detect_ms,
                                recognize_ms,
                            },
                        );

                        // Stages 5 + 6 — speaker-prefix strip + per-line gates,
                        // then join into one subtitle string.
                        let filtered =
                            filter_lines_by_gates(lines, &settings_snapshot, &roi, cooked.prepared_w);
                        for rej in &filtered.rejected {
                            // The highest-value missed-subtitle signal: text OCR
                            // read but a per-line gate discarded.
                            debug!(
                                roi = %cooked.name,
                                text = %rej.text,
                                confidence = round2(f64::from(rej.confidence)),
                                reason = ?rej.reason,
                                "ocr line dropped by per-line gate"
                            );
                        }
                        let mut kept = filtered.kept;
                        kept.retain(|line| !line.text.trim().is_empty());
                        if kept.is_empty() {
                            // Detection still sees text. An unreadable crop is
                            // not evidence that the subtitle disappeared. Drop
                            // the replay cache, but preserve tracking history.
                            stats.line_gate_dropped.fetch_add(1, Ordering::Relaxed);
                            last_rec.remove(&cooked.name);
                            last_stage_timings.remove(&cooked.name);
                            candidate_timings.remove(&cooked.name);
                            None
                        } else {
                            // Reading order is what makes the lines a sentence,
                            // on every path. Tracking defines runs and playback
                            // order by what is above what, and the joined path
                            // concatenates in slice order — so the detector's
                            // arbitrary emission order would become word order
                            // in the emitted subtitle. Sorted after the gates so
                            // the rejected-line sample still reports the first
                            // failure in the order the gates saw.
                            sort_reading_order(&mut kept);
                            let cached = last_rec.entry(cooked.name.clone()).or_default();
                            cached.lines = kept;
                            Some(cached)
                        }
                    }
                };

                // Stages 7 + 8 — debounce, then the emission-ring dedup gate.
                // Stage 7 is the ROI's choice of FSM (one subtitle per region)
                // or line tracking (one per visual line). Tracked lifetimes go
                // straight to the session; only joined re-readings use the ring. `Clear`/`None` and
                // held lines never reach the sink.
                if let Some(recognized) = feed {
                    let emit = |timings: Option<RecognitionTiming>,
                                fallback_anchor: Instant,
                                text: String,
                                text_unstripped: Option<String>,
                                lines: Vec<String>,
                                confidence: f32,
                                first_reading: bool,
                                line_lifetimes: Vec<Arc<()>>| {
                        // One instant for both the emission stamp and the end
                        // of the stabilization wait, so the logged `debounce_ms`
                        // and the queue's `emitted_at` describe the same event.
                        let emitted_at = Instant::now();
                        let (capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms) =
                            emitted_stage_fields(timings, emitted_at);
                        sink.emit(DetectedSubtitle {
                            text,
                            text_unstripped,
                            lines,
                            confidence,
                            roi_name: Some(cooked.name.clone()),
                            // The occurrence's first-recognition capture, not
                            // the emitting tick's: this is what makes the
                            // session's `e2e_ms` include the OCR stages and the
                            // disjoint stabilization wait.
                            captured_at: Some(
                                timings.map_or(fallback_anchor, |t| t.captured_at),
                            ),
                            emitted_at: Some(emitted_at),
                            capture_ms,
                            preprocess_ms,
                            detect_ms,
                            recognize_ms,
                            debounce_ms,
                            first_reading,
                            line_lifetimes,
                        });
                    };

                    match roi.multi_line.as_ref() {
                        None => {
                            let text = recognized.text();
                            let text_unstripped = recognized.text_unstripped(&text);
                            let confidence = recognized.confidence();
                            let transition =
                                debouncer.fsm_transition(&cooked.name, &text, confidence);
                            // A `Clear`/`Replace` retires the previous candidate; the text
                            // recognized on this tick is the start of a new one.
                            // Otherwise the first recognizing tick of the
                            // pending candidate stays the anchor, so an OCR
                            // re-read of the same candidate cannot rewind it.
                            if transition.retires_previous()
                                || !candidate_timings.contains_key(&cooked.name)
                            {
                                if let Some(timings) =
                                    last_stage_timings.get(&cooked.name).copied()
                                {
                                    candidate_timings.insert(cooked.name.clone(), timings);
                                }
                            }
                            if transition.emits() {
                                if debouncer.gate_emit(&cooked.name, &text) {
                                    stats.emitted.fetch_add(1, Ordering::Relaxed);
                                    // Joined mode: the region is one subtitle,
                                    // so there is no breakdown for the pump to
                                    // fall back on.
                                    let first_reading =
                                        debouncer.fsm_first_reading(&cooked.name);
                                    let timings = candidate_timings.get(&cooked.name).copied();
                                    emit(
                                        timings,
                                        cooked.captured_at,
                                        text,
                                        text_unstripped,
                                        Vec::new(),
                                        confidence,
                                        first_reading,
                                        Vec::new(),
                                    );
                                } else {
                                    stats
                                        .emission_dedup_suppressed
                                        .fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        Some(config) => {
                            // The tracker stores this packet on lines whose
                            // candidate starts now and keeps an earlier one for
                            // a re-read/confirmation. On `Unchanged`/`NoText`
                            // the cached packet (if any) is only a fallback for
                            // an impossible new line; pending lines retain
                            // their own original timing, so the flush path never
                            // depends on this ROI-wide cache.
                            let timing = last_stage_timings
                                .get(&cooked.name)
                                .copied()
                                .unwrap_or_else(|| RecognitionTiming::unmeasured(cooked.captured_at));
                            let runs = debouncer.track_with_timing(
                                &cooked.name,
                                &recognized.lines,
                                config,
                                timing,
                            );
                            stats
                                .line_tracker_held
                                .fetch_add(debouncer.tracked_held() as u64, Ordering::Relaxed);
                            // A short line waits for a second reading. Ask
                            // for that frame now rather than a full capture
                            // interval later; it is usually `Unchanged`, so
                            // it costs a capture and no OCR.
                            if debouncer.awaiting_confirmation(&cooked.name) {
                                debug!(
                                    roi = %cooked.name,
                                    "early confirmation capture requested for a short line"
                                );
                                cadence.request_confirmation();
                            }
                            for run in runs {
                                let first_reading = run.first_reading;
                                // Each run carries the first recognition tick
                                // of the line(s) it publishes — capture anchor,
                                // stage costs and recognition completion in one
                                // packet — so a speaker's new line never
                                // inherits another lifetime's older timing, and
                                // a confirmation/flush never borrows the latest
                                // ROI-wide recognition.
                                let timing = run.timing;
                                let recognized = Recognized { lines: run.lines };
                                let text = recognized.text();
                                if text.is_empty() {
                                    continue;
                                }
                                // Line lifetimes, not a text/time ring, let the
                                // session distinguish identical speaker replies.
                                stats.emitted.fetch_add(1, Ordering::Relaxed);
                                let text_unstripped = recognized.text_unstripped(&text);
                                let confidence = recognized.confidence();
                                let lines = recognized
                                    .lines
                                    .iter()
                                    .map(|l| l.text.clone())
                                    .collect::<Vec<_>>();
                                debug!(
                                    roi = %cooked.name,
                                    lines = lines.len(),
                                    text = %text,
                                    first_reading,
                                    "multi-line run emitted"
                                );
                                emit(
                                    Some(timing),
                                    cooked.captured_at,
                                    text,
                                    text_unstripped,
                                    lines,
                                    confidence,
                                    first_reading,
                                    run.line_lifetimes,
                                );
                            }
                        }
                    }
                }
            }
            _ = shutdown_rx.changed() => break,
        }
    }
}

#[cfg(test)]
mod stage_timing_tests {
    use std::time::{Duration, Instant};

    use super::{emitted_stage_fields, RecognitionTiming};

    const STAGES_MS: f64 = 5.0 + 2.0 + 8.0 + 12.0;

    /// A recognition tick captured at `anchor` whose stages (5+2+8+12 ms) ran
    /// before recognition completed at `anchor + 27 ms`.
    fn timings_at(anchor: Instant) -> RecognitionTiming {
        RecognitionTiming {
            captured_at: anchor,
            recognized_at: anchor + Duration::from_millis(27),
            capture_ms: 5.0,
            preprocess_ms: 2.0,
            detect_ms: 8.0,
            recognize_ms: 12.0,
        }
    }

    #[test]
    fn no_cached_timings_reports_all_zero() {
        // Defensive path: an emit always originates from a recognized reading,
        // but the helper must not invent a wait or stage costs when it has no
        // candidate packet.
        let anchor = Instant::now();
        let (capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms) =
            emitted_stage_fields(None, anchor);
        assert_eq!(
            (
                capture_ms,
                preprocess_ms,
                detect_ms,
                recognize_ms,
                debounce_ms
            ),
            (0.0, 0.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn emit_on_the_recognizing_tick_has_zero_debounce() {
        // Emit happens immediately after recognition (e.g. `stable_frames ==
        // 0`): the stabilization wait begins where recognition ended.
        let anchor = Instant::now();
        let timings = timings_at(anchor);
        let (capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms) =
            emitted_stage_fields(Some(timings), timings.recognized_at);
        assert_eq!(
            (capture_ms, preprocess_ms, detect_ms, recognize_ms),
            (5.0, 2.0, 8.0, 12.0)
        );
        assert_eq!(debounce_ms, 0.0);
    }

    #[test]
    fn emit_several_ticks_later_starts_the_wait_after_recognition_completed() {
        // Candidate recognized at t+27ms, emitted at t+150ms. The wait is the
        // 123ms **after** recognition, not the whole capture-to-capture span.
        let anchor = Instant::now();
        let timings = timings_at(anchor);
        let emitted_at = anchor + Duration::from_millis(150);
        let (capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms) =
            emitted_stage_fields(Some(timings), emitted_at);
        assert_eq!(
            (capture_ms, preprocess_ms, detect_ms, recognize_ms),
            (5.0, 2.0, 8.0, 12.0)
        );
        assert_eq!(debounce_ms, 123.0);
        assert!(
            debounce_ms + STAGES_MS <= (emitted_at - anchor).as_secs_f64() * 1000.0,
            "stage costs and the post-recognition wait must not overlap"
        );
    }

    #[test]
    fn a_re_recognition_of_the_pending_candidate_does_not_reset_the_anchor() {
        // The reported stages still describe the first recognizing tick even
        // though OCR re-read the candidate later, and the wait runs from that
        // tick's recognition completion to emission.
        let anchor = Instant::now();
        let timings = timings_at(anchor);
        let emitted_at = anchor + Duration::from_millis(150);
        let (capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms) =
            emitted_stage_fields(Some(timings), emitted_at);
        assert_eq!(
            (capture_ms, preprocess_ms, detect_ms, recognize_ms),
            (5.0, 2.0, 8.0, 12.0)
        );
        assert_eq!(debounce_ms, 123.0);
    }
}
