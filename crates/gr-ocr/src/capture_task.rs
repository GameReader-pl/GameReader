//! Capture task. Captures the active preset's `RoiSpec`s off the runtime
//! thread with one target-generic batched call, then forwards one
//! [`RawRoiJob`] per ROI through the raw→preprocess mpsc.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gr_core::{CaptureTargetInfo, RoiSpec};
use image::DynamicImage;
use parking_lot::Mutex as PlMutex;
use tokio::sync::{mpsc, watch};

use crate::cadence::CONFIRMATION_GAP;
use crate::capture::ScreenCapture;
use crate::gates::CaptureCadence;
use crate::sdr_colors::SdrColors;
use crate::stage_perf::{Stage, StagePerf};
use crate::types::OcrError;

/// `(name, spec)` capture list snapshot shared with the capture task, which
/// clones the inner `Arc` once per tick.
pub(crate) type SharedCaptureList = Arc<PlMutex<Arc<[(String, RoiSpec)]>>>;

/// Parallel `Arc<[RoiSpec]>` built once at activate-time so the capture task
/// can hand the underlying `&[RoiSpec]` straight to the screen-capture backend
/// without re-cloning per spec into a per-tick `Vec` — the only per-tick
/// allocation the capture task used to carry besides the screen-capture
/// syscall itself.
pub(crate) type SharedCaptureSpecs = Arc<PlMutex<Arc<[RoiSpec]>>>;

/// One tick's named crops, and how to read their colours when they are
/// tone-mapped from HDR.
type CapturedTick = (Vec<(String, DynamicImage)>, Option<SdrColors>);

#[allow(clippy::too_many_arguments)]
pub async fn run_capture_task(
    capture: Arc<dyn ScreenCapture>,
    capture_list: SharedCaptureList,
    capture_specs: SharedCaptureSpecs,
    capture_info: Arc<tokio::sync::RwLock<CaptureTargetInfo>>,
    raw_tx: mpsc::Sender<crate::provider::RawRoiJob>,
    shutdown_tx: watch::Sender<bool>,
    cadence: Arc<CaptureCadence>,
    perf: Arc<StagePerf>,
) {
    let mut shutdown_rx = shutdown_tx.subscribe();
    let mut session_capture = None;

    // Sleep-per-iteration instead of a fixed `interval` so the adaptive
    // cadence is re-read before every tick: a snap-back to the base rate takes
    // effect at most one backed-off tick later, and "skip missed ticks"
    // semantics hold by construction (the next sleep starts after the work).
    //
    // A confirmation request from the inference task (a short line waiting for
    // its second reading) cuts the wait short: the next frame is taken
    // `CONFIRMATION_GAP` after the previous capture instead of a full interval
    // later. Only the timing changes; the frame goes through the same path.
    let mut last_captured_at: Option<Instant> = None;
    // Length of the current run of failed captures. Only its first error and
    // its end are logged; every failure is counted in the 15 s perf window.
    let mut failure_streak: u32 = 0;
    loop {
        let early = tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(cadence.interval_ms())) => false,
            () = cadence.confirmation_requested() => true,
            _ = shutdown_rx.changed() => break,
        };
        if early {
            if let Some(last) = last_captured_at {
                let ready_at = tokio::time::Instant::from_std(last + CONFIRMATION_GAP);
                tokio::select! {
                    () = tokio::time::sleep_until(ready_at) => {}
                    _ = shutdown_rx.changed() => break,
                }
            }
            tracing::trace!("capture: early confirmation frame");
        }
        // Per-tick snapshot is two `Arc` clones — the lists are built
        // once at activate-time and never re-cloned into a `Vec`
        // inside the screen-capture syscall.
        let rois: Arc<[(String, RoiSpec)]> = capture_list.lock().clone();
        let specs: Arc<[RoiSpec]> = capture_specs.lock().clone();
        if rois.is_empty() {
            session_capture = None;
            continue;
        }
        let info_for_blocking = capture_info.read().await.clone();
        // One monotonic instant for the whole tick: it is the frame's
        // capture time (the left edge of the session's e2e latency)
        // and the start of the capture-stage cost below.
        let captured_at = Instant::now();
        last_captured_at = Some(captured_at);

        // Capture + crop happen together off the runtime thread (a slow
        // capture must not stall the async worker). One batched backend
        // call per tick for every target kind, then names are zipped
        // back in order. `capture_ms`, cadence, and channel semantics
        // (latest-wins via `raw_tx.try_send`) are unchanged.
        let active = session_capture.get_or_insert_with(|| {
            capture
                .session_capture()
                .unwrap_or_else(|| Arc::clone(&capture))
        });
        let capture_for_blocking = Arc::clone(active);
        let rois_for_blocking = Arc::clone(&rois);
        let specs_for_blocking = Arc::clone(&specs);
        // The blocking pool does not inherit the span either; the backend's
        // session creation, tier demotion and frame-stall events must land in
        // the session log, which is the only log players send.
        let span = tracing::Span::current();
        let capture_start = Instant::now();
        let crops = tokio::task::spawn_blocking(move || -> Result<CapturedTick, OcrError> {
            let images = span.in_scope(|| {
                capture_for_blocking.capture_target_regions(&info_for_blocking, &specs_for_blocking)
            })?;
            let sdr_colors = capture_for_blocking.sdr_colors(&info_for_blocking);
            let out = rois_for_blocking
                .iter()
                .zip(images)
                .map(|((name, _), img)| (name.clone(), img))
                .collect();
            Ok((out, sdr_colors))
        })
        .await;
        let (crops, sdr_colors) = match crops {
            Ok(Ok(captured)) => captured,
            Ok(Err(OcrError::CaptureUnavailable)) => {
                tracing::debug!("capture unavailable — stopping capture task");
                return;
            }
            Ok(Err(e)) => {
                perf.failed_capture();
                failure_streak += 1;
                if failure_streak == 1 {
                    tracing::debug!(error = %e, "capture failed; repeats are counted until it recovers");
                }
                continue;
            }
            Err(e) => {
                perf.failed_capture();
                failure_streak += 1;
                if failure_streak == 1 {
                    tracing::debug!(error = %e, "capture join failed; repeats are counted until it recovers");
                }
                continue;
            }
        };
        if failure_streak > 0 {
            tracing::debug!(failed_ticks = failure_streak, "capture recovered");
            failure_streak = 0;
        }
        let capture_ms = capture_start.elapsed().as_secs_f64() * 1_000.0;
        perf.tick();
        perf.record(Stage::Capture, capture_ms);

        for (name, crop) in crops {
            let job = crate::provider::RawRoiJob {
                name,
                crop,
                sdr_colors: sdr_colors.clone(),
                captured_at,
                capture_ms,
            };
            if raw_tx.try_send(job).is_err() {
                // Channel full → `try_send` drops *this* (newest) job.
                // With per-ROI capacity that only happens when preprocess
                // is still busy with an equally-fresh backlog. Counted, not
                // logged: under load this fires on most ticks.
                perf.dropped_job();
            }
        }
    }
}

#[cfg(test)]
mod lifetime_tests;
#[cfg(test)]
mod span_tests;
