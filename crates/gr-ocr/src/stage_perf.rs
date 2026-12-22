//! Rolling per-stage timing sampler, logged on a fixed interval for the whole
//! session.
//!
//! The pump's per-emit perf line (`gr-session`'s "session pump perf") only
//! fires when a subtitle actually reaches the sink, which is a small minority
//! of ticks — the steady-state cost of the gated-out majority is invisible
//! there. This sampler covers every tick that reaches a stage, so a change to
//! the pipeline can be shown not to have made the common path slower.
//!
//! Recording is a push onto a fixed-capacity ring under a short-lived lock; the
//! percentile math happens once per [`LOG_INTERVAL`] on the sampler task.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use tracing::debug;

/// How often the sampler logs and resets. Long enough that the log is quiet,
/// short enough that a 1-minute A/B run still yields several data points.
pub const LOG_INTERVAL: Duration = Duration::from_secs(15);

/// Samples retained per stage per window. At the 250ms base cadence a 15s
/// window is ~60 ticks per ROI, so this holds several ROIs' worth before it
/// starts overwriting — and overwriting only biases toward *recent* samples,
/// which is what we want anyway.
const CAPACITY: usize = 256;

/// Fixed-capacity ring of `f32` millisecond samples. Overwrites oldest once
/// full so a busy window can never grow the allocation.
#[derive(Debug)]
struct Ring {
    samples: Vec<f32>,
    next: usize,
}

impl Ring {
    fn new() -> Self {
        Self {
            samples: Vec::with_capacity(CAPACITY),
            next: 0,
        }
    }

    fn push(&mut self, value: f32) {
        if self.samples.len() < CAPACITY {
            self.samples.push(value);
        } else {
            self.samples[self.next] = value;
            self.next = (self.next + 1) % CAPACITY;
        }
    }

    /// Drains into `(n, p50, p95)`, leaving the ring empty for the next window.
    /// `None` when no sample was recorded — a stage that never ran should log
    /// as absent rather than as `0.0`, which would read like "free".
    ///
    /// `n` is the sample count, and it is the number that shows a gate working:
    /// read against the window's `ticks`, it is the stage's duty cycle. The
    /// percentiles alone cannot show it — a stage that stops running on three
    /// ticks out of four still reports the same per-call cost on the fourth.
    fn drain_percentiles(&mut self) -> Option<(usize, f64, f64)> {
        if self.samples.is_empty() {
            return None;
        }
        let n = self.samples.len();
        self.samples
            .sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p50 = percentile(&self.samples, 0.50);
        let p95 = percentile(&self.samples, 0.95);
        self.samples.clear();
        self.next = 0;
        Some((n, p50, p95))
    }
}

/// Nearest-rank percentile over an already-sorted slice.
fn percentile(sorted: &[f32], q: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    let last = sorted.len() - 1;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = ((sorted.len() as f64 * q).ceil() as usize).saturating_sub(1);
    f64::from(sorted[index.min(last)])
}

/// Which pipeline stage a sample belongs to.
#[derive(Debug, Clone, Copy)]
pub enum Stage {
    Capture,
    Preprocess,
    /// The pre-detect hold check. Its cost is what a skipped tick pays *instead
    /// of* `Detect` + `Recognize`, so the two counts side by side are the saving.
    Hold,
    Detect,
    Recognize,
}

#[derive(Debug)]
struct Rings {
    capture: Ring,
    preprocess: Ring,
    hold: Ring,
    detect: Ring,
    recognize: Ring,
}

/// Rolling per-stage timings for one OCR session.
#[derive(Debug)]
pub struct StagePerf {
    rings: Mutex<Rings>,
    /// Capture ticks that produced a job, whether or not they were gated out.
    ticks: AtomicU64,
    /// ROI jobs dropped because preprocess was still busy. Counted here
    /// instead of logged per frame, which under load is several lines a second.
    dropped_jobs: AtomicU64,
    /// Capture calls that returned an error.
    failed_captures: AtomicU64,
}

impl Default for StagePerf {
    fn default() -> Self {
        Self {
            rings: Mutex::new(Rings {
                capture: Ring::new(),
                preprocess: Ring::new(),
                hold: Ring::new(),
                detect: Ring::new(),
                recognize: Ring::new(),
            }),
            ticks: AtomicU64::new(0),
            dropped_jobs: AtomicU64::new(0),
            failed_captures: AtomicU64::new(0),
        }
    }
}

impl StagePerf {
    /// Record one stage timing. Zero-valued samples from stages that were
    /// skipped (see `Prepared::SKIPPED`) are dropped, so a gated tick does not
    /// drag the percentiles toward zero and hide a real regression.
    pub fn record(&self, stage: Stage, ms: f64) {
        if ms <= 0.0 {
            return;
        }
        #[allow(clippy::cast_possible_truncation)]
        let ms = ms as f32;
        let mut rings = self.rings.lock();
        match stage {
            Stage::Capture => rings.capture.push(ms),
            Stage::Preprocess => rings.preprocess.push(ms),
            Stage::Hold => rings.hold.push(ms),
            Stage::Detect => rings.detect.push(ms),
            Stage::Recognize => rings.recognize.push(ms),
        }
    }

    /// Count one capture tick that produced work.
    pub fn tick(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    /// Count one ROI job the capture task dropped because the channel was full.
    pub fn dropped_job(&self) {
        self.dropped_jobs.fetch_add(1, Ordering::Relaxed);
    }

    /// Count one capture call that failed.
    pub fn failed_capture(&self) {
        self.failed_captures.fetch_add(1, Ordering::Relaxed);
    }

    /// Log the window's percentiles and reset. Silent when the window saw no
    /// ticks at all, so a paused session does not spam the log.
    pub fn log_window(&self) {
        let ticks = self.ticks.swap(0, Ordering::Relaxed);
        let dropped_jobs = self.dropped_jobs.swap(0, Ordering::Relaxed);
        let failed_captures = self.failed_captures.swap(0, Ordering::Relaxed);
        if ticks == 0 && failed_captures == 0 {
            return;
        }
        let (capture, preprocess, hold, detect, recognize) = {
            let mut rings = self.rings.lock();
            (
                rings.capture.drain_percentiles(),
                rings.preprocess.drain_percentiles(),
                rings.hold.drain_percentiles(),
                rings.detect.drain_percentiles(),
                rings.recognize.drain_percentiles(),
            )
        };
        // The `*_n` counts are what make a gate visible: `detect_n` well below
        // `ticks` with `hold_n` making up the difference is the hold gate
        // working, and `recognize_n` near zero over a held subtitle is the
        // crop-signature gate working.
        // DEBUG: one line per 15 s window, developer mode only.
        debug!(
            ticks,
            window_s = LOG_INTERVAL.as_secs(),
            dropped_jobs,
            failed_captures,
            capture_n = capture.map(|(n, ..)| n),
            capture_p50 = capture.map(|(_, p50, _)| gr_core::round2(p50)),
            capture_p95 = capture.map(|(.., p95)| gr_core::round2(p95)),
            preprocess_n = preprocess.map(|(n, ..)| n),
            preprocess_p50 = preprocess.map(|(_, p50, _)| gr_core::round2(p50)),
            preprocess_p95 = preprocess.map(|(.., p95)| gr_core::round2(p95)),
            hold_n = hold.map(|(n, ..)| n),
            hold_p50 = hold.map(|(_, p50, _)| gr_core::round2(p50)),
            hold_p95 = hold.map(|(.., p95)| gr_core::round2(p95)),
            detect_n = detect.map(|(n, ..)| n),
            detect_p50 = detect.map(|(_, p50, _)| gr_core::round2(p50)),
            detect_p95 = detect.map(|(.., p95)| gr_core::round2(p95)),
            recognize_n = recognize.map(|(n, ..)| n),
            recognize_p50 = recognize.map(|(_, p50, _)| gr_core::round2(p50)),
            recognize_p95 = recognize.map(|(.., p95)| gr_core::round2(p95)),
            "ocr stage perf (rolling window)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let sorted: Vec<f32> = (1..=100).map(|n| n as f32).collect();
        assert!((percentile(&sorted, 0.50) - 50.0).abs() < f64::EPSILON);
        assert!((percentile(&sorted, 0.95) - 95.0).abs() < f64::EPSILON);
    }

    #[test]
    fn single_sample_is_both_percentiles() {
        let mut ring = Ring::new();
        ring.push(7.5);
        let (n, p50, p95) = ring.drain_percentiles().expect("one sample");
        assert_eq!(n, 1);
        assert!((p50 - 7.5).abs() < 1e-6);
        assert!((p95 - 7.5).abs() < 1e-6);
    }

    /// The count is the whole point of the gate instrumentation: a stage that
    /// ran on 15 of 60 ticks has to be distinguishable from one that ran on all
    /// 60 at the same per-call cost.
    #[test]
    fn the_sample_count_reports_the_stages_duty_cycle() {
        let perf = StagePerf::default();
        for _ in 0..60 {
            perf.tick();
        }
        for _ in 0..15 {
            perf.record(Stage::Detect, 9.0);
        }
        for _ in 0..45 {
            perf.record(Stage::Hold, 0.3);
        }
        let mut rings = perf.rings.lock();
        assert_eq!(rings.detect.drain_percentiles().map(|(n, ..)| n), Some(15));
        assert_eq!(rings.hold.drain_percentiles().map(|(n, ..)| n), Some(45));
    }

    #[test]
    fn drain_resets_the_window() {
        let mut ring = Ring::new();
        ring.push(1.0);
        assert!(ring.drain_percentiles().is_some());
        assert!(
            ring.drain_percentiles().is_none(),
            "a drained window reports absent, not zero"
        );
    }

    #[test]
    fn ring_is_bounded_and_keeps_the_newest_samples() {
        let mut ring = Ring::new();
        for n in 0..(CAPACITY * 3) {
            ring.push(n as f32);
        }
        assert_eq!(ring.samples.len(), CAPACITY, "capacity is never exceeded");
        // Everything retained comes from the most recent CAPACITY pushes.
        let oldest_kept = (CAPACITY * 3 - CAPACITY) as f32;
        assert!(ring.samples.iter().all(|&s| s >= oldest_kept));
    }

    #[test]
    fn skipped_stages_do_not_pull_percentiles_toward_zero() {
        let perf = StagePerf::default();
        perf.tick();
        // `Prepared::SKIPPED` reports 0.0 for stages that never ran.
        perf.record(Stage::Detect, 0.0);
        perf.record(Stage::Detect, 10.0);
        let mut rings = perf.rings.lock();
        let (n, p50, _) = rings.detect.drain_percentiles().expect("one real sample");
        assert_eq!(n, 1, "the skipped stage's 0.0 was not counted");
        assert!((p50 - 10.0).abs() < 1e-6);
    }

    #[test]
    fn quiet_window_logs_nothing_and_stays_quiet() {
        let perf = StagePerf::default();
        // No ticks recorded — `log_window` must not reset anything it did not
        // report, so a later real window still sees its samples.
        perf.log_window();
        perf.record(Stage::Capture, 3.0);
        perf.tick();
        assert_eq!(perf.ticks.load(Ordering::Relaxed), 1);
        assert_eq!(perf.rings.lock().capture.samples.len(), 1);
    }
}
