//! Duplicate/stale activation filtering for the portal backend.
//!
//! The portal emits `Activated`/`Deactivated` pairs, but a compositor or
//! portal restart can duplicate an activation or deliver it without the
//! matching release. One-shot actions must keep the same "one press per
//! release" contract as the native backend; repeatable volume/speed actions
//! must not dispatch twice for one identical portal timestamp.

use std::collections::HashSet;
use std::time::Duration;

use gr_core::ShortcutAction;

#[derive(Debug, Default)]
pub(crate) struct ActivationGate {
    pressed: HashSet<ShortcutAction>,
    last: Option<(ShortcutAction, Duration)>,
}

impl ActivationGate {
    /// Returns `true` when this activation should dispatch.
    pub(crate) fn activate(
        &mut self,
        action: ShortcutAction,
        once_per_press: bool,
        timestamp: Duration,
    ) -> bool {
        if self.last.is_some_and(|(last_action, last_timestamp)| {
            last_action == action && last_timestamp == timestamp
        }) {
            return false;
        }
        self.last = Some((action, timestamp));
        if once_per_press && !self.pressed.insert(action) {
            return false;
        }
        true
    }

    pub(crate) fn deactivate(&mut self, action: ShortcutAction) {
        self.pressed.remove(&action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_actions_wait_for_release() {
        let mut gate = ActivationGate::default();
        assert!(gate.activate(ShortcutAction::Skip, true, Duration::from_millis(1)));
        assert!(!gate.activate(ShortcutAction::Skip, true, Duration::from_millis(2)));
        gate.deactivate(ShortcutAction::Skip);
        assert!(gate.activate(ShortcutAction::Skip, true, Duration::from_millis(3)));
    }

    #[test]
    fn repeatable_actions_dispatch_repeated_presses() {
        let mut gate = ActivationGate::default();
        assert!(gate.activate(ShortcutAction::VolumeUp, false, Duration::from_millis(1)));
        assert!(gate.activate(ShortcutAction::VolumeUp, false, Duration::from_millis(2)));
    }

    #[test]
    fn identical_portal_timestamp_is_never_dispatched_twice() {
        let mut gate = ActivationGate::default();
        assert!(gate.activate(ShortcutAction::VolumeUp, false, Duration::from_millis(7)));
        assert!(!gate.activate(ShortcutAction::VolumeUp, false, Duration::from_millis(7)));
        // A different action at the same instant is a genuinely different
        // shortcut, not a duplicate.
        assert!(gate.activate(ShortcutAction::VolumeDown, false, Duration::from_millis(7)));
    }
}
