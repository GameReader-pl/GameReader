//! Reports when a capture backend stops publishing new frames.
//!
//! WGC and DXGI publish a frame only when the captured content is presented
//! again; between deliveries the backend keeps handing out the last frame it
//! received. A game that bypasses desktop composition (exclusive fullscreen,
//! some frame-generation setups) can stop those deliveries while it keeps
//! running, and OCR then reads the same old picture for minutes. This module
//! only makes that visible in the session log; it does not change the tier.

use std::fmt;
use std::time::{Duration, Instant};

use tracing::{info, warn};

/// How long without a new frame counts as a stall. A running game presents
/// many times a second, so five seconds without one is well past any
/// legitimate gap while still short against a subtitle's screen time.
pub(crate) const STALL_THRESHOLD: Duration = Duration::from_secs(5);

/// A stall transition worth one log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StallEvent {
    /// The newest frame is at least [`STALL_THRESHOLD`] old.
    Stalled { frame_age: Duration },
    /// A new frame arrived after a reported stall. `gap` is the time between
    /// the last frame before the stall and this one.
    Resumed { gap: Duration },
}

/// Remembers whether the current stall was already reported, so each stall
/// produces exactly one warning and one recovery line.
#[derive(Debug, Default)]
pub(crate) struct FrameStallMonitor {
    /// Arrival instant of the newest frame when the stall was reported.
    stalled_frame: Option<Instant>,
}

impl FrameStallMonitor {
    /// Feeds the arrival time of the frame being read and the current time.
    #[must_use]
    pub(crate) fn observe(
        &mut self,
        frame_arrived_at: Instant,
        now: Instant,
    ) -> Option<StallEvent> {
        if let Some(stalled_frame) = self.stalled_frame {
            if frame_arrived_at <= stalled_frame {
                return None;
            }
            self.stalled_frame = None;
            return Some(StallEvent::Resumed {
                gap: frame_arrived_at.saturating_duration_since(stalled_frame),
            });
        }
        let frame_age = now.saturating_duration_since(frame_arrived_at);
        if frame_age < STALL_THRESHOLD {
            return None;
        }
        self.stalled_frame = Some(frame_arrived_at);
        Some(StallEvent::Stalled { frame_age })
    }

    /// [`observe`](Self::observe) followed by the matching log line.
    pub(crate) fn observe_and_log(
        &mut self,
        tier: &'static str,
        target: &dyn fmt::Debug,
        frame_arrived_at: Instant,
    ) {
        match self.observe(frame_arrived_at, Instant::now()) {
            Some(StallEvent::Stalled { frame_age }) => warn!(
                tier,
                target = ?target,
                frame_age_ms = millis(frame_age),
                "capture backend delivered no new frame; OCR is reading a stale image \
                 (the game may bypass desktop composition, e.g. exclusive fullscreen)"
            ),
            Some(StallEvent::Resumed { gap }) => info!(
                tier,
                target = ?target,
                gap_ms = millis(gap),
                "capture backend frames resumed"
            ),
            None => {}
        }
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn fresh_frames_report_nothing() {
        let start = Instant::now();
        let mut monitor = FrameStallMonitor::default();
        assert_eq!(monitor.observe(start, start + secs(1)), None);
        assert_eq!(monitor.observe(start + secs(2), start + secs(6)), None);
    }

    #[test]
    fn a_stall_is_reported_once_then_its_recovery_once() {
        let start = Instant::now();
        let mut monitor = FrameStallMonitor::default();
        assert_eq!(
            monitor.observe(start, start + secs(5)),
            Some(StallEvent::Stalled { frame_age: secs(5) })
        );
        assert_eq!(monitor.observe(start, start + secs(40)), None);
        assert_eq!(
            monitor.observe(start + secs(46), start + secs(46)),
            Some(StallEvent::Resumed { gap: secs(46) })
        );
        assert_eq!(monitor.observe(start + secs(47), start + secs(48)), None);
    }

    #[test]
    fn a_second_stall_is_reported_again() {
        let start = Instant::now();
        let mut monitor = FrameStallMonitor::default();
        let _ = monitor.observe(start, start + secs(6));
        let _ = monitor.observe(start + secs(10), start + secs(10));
        assert_eq!(
            monitor.observe(start + secs(10), start + secs(16)),
            Some(StallEvent::Stalled { frame_age: secs(6) })
        );
    }
}
