//! Adaptive capture cadence shared between the capture task (reads the
//! interval every tick) and the preprocess task (feeds activity back). Global
//! by design — the capture ticker is global — so backoff engages only when
//! *every* ROI has been quiet and no subtitle is held.
//!
//! It also carries the inference task's request for an early confirmation
//! capture: a short tracked line needs a second reading before it is emitted,
//! and waiting a full `capture_interval` for it was the whole of the latency
//! on short captions.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::Notify;

use crate::gate_stats::GateStats;
use crate::settings::PipelineSettings;

#[derive(Debug)]
pub struct CaptureCadence {
    enabled: bool,
    base_ms: u64,
    max_ms: u64,
    backoff_after_quiet_ticks: u32,
    interval_ms: AtomicU64,
    quiet_streak: AtomicU32,
    /// One stored permit: a request made while the capture task is busy is
    /// honoured on its next wait instead of being lost.
    confirmation: Notify,
}

/// Minimum time between the frame that first read a short line and the early
/// frame that confirms it. Two frames at 60 fps (one at 30 fps), so the
/// confirming capture shows a frame the game rendered again rather than the
/// same compositor output.
pub const CONFIRMATION_GAP: Duration = Duration::from_millis(30);

impl CaptureCadence {
    #[must_use]
    pub fn new(settings: &PipelineSettings) -> Self {
        let base_ms = settings.capture_interval_ms.max(1);
        Self {
            enabled: settings.adaptive_capture,
            base_ms,
            max_ms: settings.backoff_max_interval_ms.max(base_ms),
            backoff_after_quiet_ticks: settings.backoff_after_quiet_ticks.max(1),
            interval_ms: AtomicU64::new(base_ms),
            quiet_streak: AtomicU32::new(0),
            confirmation: Notify::new(),
        }
    }

    /// Ask the capture task for an extra frame [`CONFIRMATION_GAP`] after the
    /// last capture instead of at the next regular tick.
    pub fn request_confirmation(&self) {
        self.confirmation.notify_one();
    }

    /// Resolves when [`Self::request_confirmation`] has been called, including
    /// a request made before this wait started.
    pub async fn confirmation_requested(&self) {
        self.confirmation.notified().await;
    }

    /// Current capture interval; the capture task reads this before every tick
    /// so snap-back takes effect at most one backed-off tick later.
    #[must_use]
    pub fn interval_ms(&self) -> u64 {
        self.interval_ms.load(Ordering::Relaxed)
    }

    /// Something happened (changed frame, visible/held subtitle): reset to the
    /// base interval immediately.
    pub fn mark_active(&self) {
        self.quiet_streak.store(0, Ordering::Relaxed);
        self.interval_ms.store(self.base_ms, Ordering::Relaxed);
    }

    /// One quiet ROI job (Unchanged/NoText while nothing is held). The streak
    /// is scaled by `roi_count` so the wall-clock backoff rate is independent
    /// of how many ROIs the preset captures per tick.
    pub fn mark_quiet(&self, roi_count: u32, stats: &GateStats) {
        if !self.enabled {
            return;
        }
        let streak = self.quiet_streak.fetch_add(1, Ordering::Relaxed) + 1;
        if streak
            >= self
                .backoff_after_quiet_ticks
                .saturating_mul(roi_count.max(1))
        {
            self.quiet_streak.store(0, Ordering::Relaxed);
            let cur = self.interval_ms.load(Ordering::Relaxed);
            let next = next_interval(cur, self.max_ms);
            if next != cur {
                self.interval_ms.store(next, Ordering::Relaxed);
                stats.capture_backoffs.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// One backoff step: double the interval, capped at `max`.
#[must_use]
pub(crate) fn next_interval(cur: u64, max: u64) -> u64 {
    cur.saturating_mul(2).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PipelineSettings;

    #[test]
    fn next_interval_steps_and_caps() {
        assert_eq!(next_interval(250, 500), 500);
        assert_eq!(next_interval(500, 500), 500);
        assert_eq!(next_interval(100, 1000), 200);
    }

    #[test]
    fn cadence_backs_off_after_quiet_streak_and_resets_on_activity() {
        let s = PipelineSettings {
            backoff_after_quiet_ticks: 3,
            ..PipelineSettings::default()
        };
        let cadence = CaptureCadence::new(&s);
        let stats = GateStats::default();
        assert_eq!(cadence.interval_ms(), 250);
        // Streak scales with roi_count: 3 ticks × 2 ROIs = 6 quiet jobs.
        for _ in 0..5 {
            cadence.mark_quiet(2, &stats);
        }
        assert_eq!(cadence.interval_ms(), 250);
        cadence.mark_quiet(2, &stats);
        assert_eq!(cadence.interval_ms(), 500);
        assert_eq!(stats.capture_backoffs.load(Ordering::Relaxed), 1);
        // Capped at backoff_max_interval_ms (500): further quiet stays put.
        for _ in 0..6 {
            cadence.mark_quiet(2, &stats);
        }
        assert_eq!(cadence.interval_ms(), 500);
        assert_eq!(stats.capture_backoffs.load(Ordering::Relaxed), 1);
        // Activity snaps straight back to base.
        cadence.mark_active();
        assert_eq!(cadence.interval_ms(), 250);
    }

    #[tokio::test]
    async fn confirmation_request_made_before_the_wait_is_not_lost() {
        let cadence = CaptureCadence::new(&PipelineSettings::default());
        cadence.request_confirmation();
        tokio::time::timeout(Duration::from_millis(500), cadence.confirmation_requested())
            .await
            .expect("a stored request must resolve the next wait immediately");
    }

    #[tokio::test]
    async fn confirmation_wait_blocks_without_a_request() {
        let cadence = CaptureCadence::new(&PipelineSettings::default());
        let waited =
            tokio::time::timeout(Duration::from_millis(20), cadence.confirmation_requested()).await;
        assert!(
            waited.is_err(),
            "no request was made, so the wait must not resolve"
        );
    }

    #[test]
    fn cadence_disabled_never_backs_off() {
        let s = PipelineSettings {
            adaptive_capture: false,
            backoff_after_quiet_ticks: 1,
            ..PipelineSettings::default()
        };
        let cadence = CaptureCadence::new(&s);
        let stats = GateStats::default();
        for _ in 0..10 {
            cadence.mark_quiet(1, &stats);
        }
        assert_eq!(cadence.interval_ms(), 250);
    }
}
