//! Ducking transition policy.
//!
//! Pure decision function: given the current duck state, the source's
//! activity, and how long it has been inactive, return whether a transition
//! should happen right now. Kept separate from the audio thread so it is
//! trivially unit-testable.

use std::time::Duration;

use gr_core::AudioDucking;

/// How long the source must stay inactive before other applications' volume is
/// restored. Prevents duck/restore pumping across the natural gaps between
/// consecutive subtitle lines.
pub(super) const DUCK_RELEASE: Duration = Duration::from_secs(1);

/// How often the duck is re-applied while it is held.
///
/// An OS ducker only ever sees the audio sessions that exist at the moment it runs, so
/// an app that starts playing *during* a subtitle line would otherwise stay at full
/// volume for the rest of the burst. Re-applying picks it up within this interval.
/// One second is short enough not to be noticed and long enough that the cost (one
/// session enumeration) stays negligible next to the 100 ms control tick.
pub(super) const DUCK_REFRESH: Duration = Duration::from_secs(1);

/// What the control loop should do about ducking this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DuckAction {
    /// Engage ducking.
    Duck,
    /// Put other applications back.
    Restore,
    /// Re-apply the current level, catching sessions that started since the last pass.
    Refresh,
    /// Nothing to do.
    Hold,
}

/// Ducking decision with release hold: duck as soon as the source is active, restore
/// only after it has been inactive for [`DUCK_RELEASE`], and refresh every
/// [`DUCK_REFRESH`] in between. `since_applied` is the time since the last `Duck` or
/// `Refresh`. Pure for testability.
pub(super) fn duck_action(
    ducked: bool,
    active: bool,
    inactive_for: Duration,
    since_applied: Duration,
) -> DuckAction {
    if active && !ducked {
        DuckAction::Duck
    } else if ducked && !active && inactive_for >= DUCK_RELEASE {
        DuckAction::Restore
    } else if ducked && since_applied >= DUCK_REFRESH {
        DuckAction::Refresh
    } else {
        DuckAction::Hold
    }
}

/// Restore other apps and clear the flag, if currently ducked.
///
/// Used when the user switches ducking off mid-session, which should not wait out
/// [`DUCK_RELEASE`]. Shutdown does *not* go through here: the control loop restores
/// unconditionally on exit, because the adapter can still owe work after a failed
/// restore has already cleared this flag.
pub(super) fn restore_if_ducked(ducking: &dyn AudioDucking, ducked: &mut bool) {
    if *ducked {
        tracing::debug!(action = "restore", "audio ducking transition");
        ducking.restore();
        *ducked = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{duck_action, DuckAction, DUCK_REFRESH, DUCK_RELEASE};
    use std::time::Duration;

    const FRESH: Duration = Duration::ZERO;

    #[test]
    fn ducks_immediately_and_restores_after_hold() {
        // Inactive but not ducked: nothing to do.
        assert_eq!(
            duck_action(false, false, Duration::ZERO, FRESH),
            DuckAction::Hold
        );
        // Becomes active: duck right away.
        assert_eq!(
            duck_action(false, true, Duration::ZERO, FRESH),
            DuckAction::Duck
        );
        // Goes quiet: hold through short gaps between lines…
        assert_eq!(
            duck_action(true, false, DUCK_RELEASE - Duration::from_millis(1), FRESH),
            DuckAction::Hold
        );
        // …and restore once the gap outlasts the release hold.
        assert_eq!(
            duck_action(true, false, DUCK_RELEASE, FRESH),
            DuckAction::Restore
        );
        // Still active and freshly applied: stay put.
        assert_eq!(
            duck_action(true, true, Duration::ZERO, FRESH),
            DuckAction::Hold
        );
    }

    #[test]
    fn refreshes_a_held_duck_so_new_sessions_are_caught() {
        assert_eq!(
            duck_action(true, true, Duration::ZERO, DUCK_REFRESH),
            DuckAction::Refresh
        );
        // A stale duck that is also past its release hold restores rather than
        // refreshing — letting go wins over topping up.
        assert_eq!(
            duck_action(true, false, DUCK_RELEASE, DUCK_REFRESH),
            DuckAction::Restore
        );
        // Nothing is refreshed while not ducked.
        assert_eq!(
            duck_action(false, false, Duration::ZERO, DUCK_REFRESH),
            DuckAction::Hold
        );
    }
}
