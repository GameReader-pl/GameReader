//! Per-session tally of pipeline drop-gate outcomes, logged once on graceful
//! shutdown so the operator can see which gate discards the most frames /
//! subtitles. All counters are best-effort (`Relaxed`) and never affect control
//! flow — they exist purely to diagnose missed subtitles.

use std::sync::atomic::{AtomicU64, Ordering};

use tracing::{debug, info};

#[derive(Debug, Default)]
pub struct GateStats {
    /// Changed frame rejected by the per-ROI signal-mask (no subtitle colour).
    pub signal_mask_fail: AtomicU64,
    /// Changed frame where the detector found no text boxes.
    pub detection_empty: AtomicU64,
    /// Detected text unchanged over a moving background (recognition skipped).
    pub crop_sig_unchanged: AtomicU64,
    /// Recognized a frame but every line failed the length/confidence gate.
    pub line_gate_dropped: AtomicU64,
    /// FSM asked to emit but the emission-dedup ring suppressed it.
    pub emission_dedup_suppressed: AtomicU64,
    /// Subtitles actually emitted to the sink.
    pub emitted: AtomicU64,
    /// Lines a multi-line ROI kept on screen after already emitting them —
    /// the repeats the tracker suppressed. Summed per frame, so this is a
    /// "how much did tracking save" figure, not a count of distinct lines.
    pub line_tracker_held: AtomicU64,
    /// Capture-interval backoff steps taken while everything was quiet.
    pub capture_backoffs: AtomicU64,
    /// Ticks the hold gate answered from its anchor, skipping *both* models.
    /// Against the tick count this is the CPU the gate saved.
    pub hold_skipped: AtomicU64,
    /// Forced detections after the hold gate's consecutive-skip budget ran out.
    /// The safety backstop firing; should be roughly `hold_skipped / budget`.
    pub hold_redetects: AtomicU64,
    /// Hold misses because the ROI changed size between ticks — the two frames
    /// were not comparable at all. A non-zero count here means the capture
    /// geometry is moving, not the subtitle.
    pub hold_miss_resized: AtomicU64,
    /// Hold misses because one side had too little ink to compare.
    pub hold_miss_sparse: AtomicU64,
    /// Hold misses because the ink really did move beyond tolerance. This is the
    /// one that means "the tolerance is where the tuning question lives"; the
    /// per-miss `debug` line carries the distances against their budgets.
    pub hold_miss_moved: AtomicU64,
}

/// Snapshot of every counter, for logging a window's deltas.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GateStatsSnapshot {
    emitted: u64,
    crop_sig_unchanged: u64,
    signal_mask_fail: u64,
    detection_empty: u64,
    line_gate_dropped: u64,
    emission_dedup_suppressed: u64,
    line_tracker_held: u64,
    capture_backoffs: u64,
    hold_skipped: u64,
    hold_redetects: u64,
    hold_miss_resized: u64,
    hold_miss_sparse: u64,
    hold_miss_moved: u64,
}

impl GateStats {
    fn snapshot(&self) -> GateStatsSnapshot {
        GateStatsSnapshot {
            emitted: self.emitted.load(Ordering::Relaxed),
            crop_sig_unchanged: self.crop_sig_unchanged.load(Ordering::Relaxed),
            signal_mask_fail: self.signal_mask_fail.load(Ordering::Relaxed),
            detection_empty: self.detection_empty.load(Ordering::Relaxed),
            line_gate_dropped: self.line_gate_dropped.load(Ordering::Relaxed),
            emission_dedup_suppressed: self.emission_dedup_suppressed.load(Ordering::Relaxed),
            line_tracker_held: self.line_tracker_held.load(Ordering::Relaxed),
            capture_backoffs: self.capture_backoffs.load(Ordering::Relaxed),
            hold_skipped: self.hold_skipped.load(Ordering::Relaxed),
            hold_redetects: self.hold_redetects.load(Ordering::Relaxed),
            hold_miss_resized: self.hold_miss_resized.load(Ordering::Relaxed),
            hold_miss_sparse: self.hold_miss_sparse.load(Ordering::Relaxed),
            hold_miss_moved: self.hold_miss_moved.load(Ordering::Relaxed),
        }
    }

    /// Log what changed since `previous`, and return the new snapshot to carry
    /// into the next window. Silent when nothing moved, so an idle session does
    /// not spam the log.
    ///
    /// Per-window rather than shutdown-only because the gate hit rates are what
    /// a live tuning session needs to read *while* a subtitle is on screen —
    /// waiting for the session summary means stopping the game to see whether a
    /// gate fired.
    pub(crate) fn log_window(&self, previous: GateStatsSnapshot) -> GateStatsSnapshot {
        let now = self.snapshot();
        let d = GateStatsSnapshot {
            emitted: now.emitted - previous.emitted,
            crop_sig_unchanged: now.crop_sig_unchanged - previous.crop_sig_unchanged,
            signal_mask_fail: now.signal_mask_fail - previous.signal_mask_fail,
            detection_empty: now.detection_empty - previous.detection_empty,
            line_gate_dropped: now.line_gate_dropped - previous.line_gate_dropped,
            emission_dedup_suppressed: now.emission_dedup_suppressed
                - previous.emission_dedup_suppressed,
            line_tracker_held: now.line_tracker_held - previous.line_tracker_held,
            capture_backoffs: now.capture_backoffs - previous.capture_backoffs,
            hold_skipped: now.hold_skipped - previous.hold_skipped,
            hold_redetects: now.hold_redetects - previous.hold_redetects,
            hold_miss_resized: now.hold_miss_resized - previous.hold_miss_resized,
            hold_miss_sparse: now.hold_miss_sparse - previous.hold_miss_sparse,
            hold_miss_moved: now.hold_miss_moved - previous.hold_miss_moved,
        };
        if d.is_quiet() {
            return now;
        }
        // DEBUG: one line per 15 s window, developer mode only. The
        // shutdown summary below stays INFO.
        debug!(
            emitted = d.emitted,
            hold_skipped = d.hold_skipped,
            hold_redetects = d.hold_redetects,
            hold_miss_resized = d.hold_miss_resized,
            hold_miss_sparse = d.hold_miss_sparse,
            hold_miss_moved = d.hold_miss_moved,
            crop_sig_unchanged = d.crop_sig_unchanged,
            signal_mask_fail = d.signal_mask_fail,
            detection_empty = d.detection_empty,
            line_gate_dropped = d.line_gate_dropped,
            emission_dedup_suppressed = d.emission_dedup_suppressed,
            line_tracker_held = d.line_tracker_held,
            capture_backoffs = d.capture_backoffs,
            "ocr gate stats (rolling window)"
        );
        now
    }

    pub(crate) fn log_summary(&self) {
        let s = self.snapshot();
        info!(
            emitted = s.emitted,
            hold_skipped = s.hold_skipped,
            hold_redetects = s.hold_redetects,
            hold_miss_resized = s.hold_miss_resized,
            hold_miss_sparse = s.hold_miss_sparse,
            hold_miss_moved = s.hold_miss_moved,
            crop_sig_unchanged = s.crop_sig_unchanged,
            signal_mask_fail = s.signal_mask_fail,
            detection_empty = s.detection_empty,
            line_gate_dropped = s.line_gate_dropped,
            emission_dedup_suppressed = s.emission_dedup_suppressed,
            line_tracker_held = s.line_tracker_held,
            capture_backoffs = s.capture_backoffs,
            "ocr gate stats (session summary)"
        );
    }
}

impl GateStatsSnapshot {
    fn is_quiet(self) -> bool {
        self.emitted == 0
            && self.crop_sig_unchanged == 0
            && self.signal_mask_fail == 0
            && self.detection_empty == 0
            && self.line_gate_dropped == 0
            && self.emission_dedup_suppressed == 0
            && self.line_tracker_held == 0
            && self.capture_backoffs == 0
            && self.hold_skipped == 0
            && self.hold_redetects == 0
            && self.hold_miss_resized == 0
            && self.hold_miss_sparse == 0
            && self.hold_miss_moved == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_logs_deltas_and_carries_the_snapshot_forward() {
        let stats = GateStats::default();
        stats.hold_skipped.fetch_add(10, Ordering::Relaxed);
        let first = stats.log_window(GateStatsSnapshot::default());
        assert_eq!(first.hold_skipped, 10);

        // The next window must report 5, not 15.
        stats.hold_skipped.fetch_add(5, Ordering::Relaxed);
        let second = stats.log_window(first);
        assert_eq!(second.hold_skipped, 15);
    }

    #[test]
    fn an_unchanged_window_is_quiet() {
        let stats = GateStats::default();
        let snap = stats.snapshot();
        assert!(
            stats.log_window(snap).eq_counts(&snap),
            "nothing moved, so the snapshot is unchanged"
        );
    }

    impl GateStatsSnapshot {
        fn eq_counts(&self, other: &Self) -> bool {
            self.emitted == other.emitted && self.hold_skipped == other.hold_skipped
        }
    }
}
