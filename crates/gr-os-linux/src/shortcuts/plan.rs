//! Portal registration plan and status projection.
//!
//! Everything here is pure: the async worker maps portal responses onto these
//! functions, which keeps the status contract (pending vs failed vs
//! unsupported, per-binding reasons) unit-testable without a live desktop
//! portal.

use ashpd::desktop::global_shortcuts::NewShortcut;
use gr_core::{
    ShortcutAction, ShortcutBackend, ShortcutBindingState, ShortcutBindingStatus,
    ShortcutRuntimeState, ShortcutStatus, ShortcutsSettings,
};
use tracing::debug;

use super::accelerator::to_xdg_trigger;

#[derive(Debug, Clone)]
pub(crate) struct PlannedBinding {
    pub(crate) id: String,
    pub(crate) action: ShortcutAction,
    pub(crate) accelerator: String,
    pub(crate) preferred_trigger: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RegistrationPlan {
    bindings: Vec<PlannedBinding>,
}

impl RegistrationPlan {
    pub(crate) fn new(settings: &ShortcutsSettings) -> Self {
        let bindings = settings
            .bindings
            .iter()
            .enumerate()
            .map(|(index, binding)| {
                let preferred_trigger = match to_xdg_trigger(&binding.accelerator) {
                    Ok(trigger) => Some(trigger),
                    Err(error) => {
                        debug!(
                            accelerator = %binding.accelerator,
                            %error,
                            "portal preferred trigger omitted; the user can assign it in the portal dialog"
                        );
                        None
                    }
                };
                // A settings list can contain the same action twice (the
                // validator only rejects duplicate accelerators). The portal
                // identifies shortcuts by app-provided id, so the index keeps
                // those entries distinct.
                PlannedBinding {
                    id: format!("{}-{index}", binding.action.as_str()),
                    action: binding.action,
                    accelerator: binding.accelerator.clone(),
                    preferred_trigger,
                }
            })
            .collect();
        Self { bindings }
    }

    pub(crate) fn new_shortcuts(&self) -> Vec<NewShortcut> {
        self.bindings
            .iter()
            .map(|binding| {
                let mut shortcut = NewShortcut::new(binding.id.as_str(), binding.action.label());
                if let Some(trigger) = binding.preferred_trigger.as_deref() {
                    shortcut = shortcut.preferred_trigger(trigger);
                }
                shortcut
            })
            .collect()
    }

    pub(crate) fn action_for_id(&self, id: &str) -> Option<ShortcutAction> {
        self.bindings
            .iter()
            .find(|binding| binding.id == id)
            .map(|binding| binding.action)
    }

    pub(crate) fn pending(&self, reason: &str) -> ShortcutStatus {
        self.all(ShortcutBindingState::Pending, reason)
    }

    pub(crate) fn unsupported(&self, reason: &str) -> ShortcutStatus {
        self.all(ShortcutBindingState::Unsupported, reason)
    }

    pub(crate) fn failed(&self, reason: &str) -> ShortcutStatus {
        self.all(ShortcutBindingState::Failed, reason)
    }

    pub(crate) fn bound(&self, bound: &[(String, String)]) -> ShortcutStatus {
        let bindings = self
            .bindings
            .iter()
            .map(|planned| {
                match bound
                    .iter()
                    .find(|(id, _)| id == &planned.id)
                    .map(|(_, trigger)| trigger)
                {
                    Some(trigger) => ShortcutBindingStatus::registered(
                        planned.action,
                        planned.accelerator.clone(),
                        Some(trigger.clone()).filter(|description| !description.is_empty()),
                    ),
                    None => ShortcutBindingStatus::new(
                        planned.action,
                        planned.accelerator.clone(),
                        ShortcutBindingState::Failed,
                        Some("the desktop portal did not approve this shortcut".to_owned()),
                    ),
                }
            })
            .collect::<Vec<_>>();
        let reason = if bindings
            .iter()
            .all(|binding| binding.state != ShortcutBindingState::Registered)
            && bindings
                .iter()
                .any(|binding| binding.state == ShortcutBindingState::Failed)
        {
            Some("the desktop portal did not bind any of the requested shortcuts".to_owned())
        } else {
            None
        };
        ShortcutStatus::with_reason(ShortcutBackend::Portal, bindings, reason)
    }

    /// Applies `ShortcutsChanged` as the authoritative current binding set.
    ///
    /// The portal can let the user rebind shortcuts from its own UI; rows that
    /// disappear from the announced set are no longer active and must not keep
    /// claiming they are.
    pub(crate) fn changed(&self, changed: &[(String, String)]) -> ShortcutStatus {
        let mut status = self.bound(changed);
        if status.state == ShortcutRuntimeState::Partial {
            status.reason = Some("the desktop portal changed some shortcut bindings".to_owned());
        }
        status
    }

    fn all(&self, state: ShortcutBindingState, reason: &str) -> ShortcutStatus {
        let bindings = self
            .bindings
            .iter()
            .map(|binding| {
                ShortcutBindingStatus::new(
                    binding.action,
                    binding.accelerator.clone(),
                    state,
                    Some(reason.to_owned()),
                )
            })
            .collect();
        ShortcutStatus::with_reason(ShortcutBackend::Portal, bindings, Some(reason.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::ShortcutBinding;

    fn rows(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(id, trigger)| ((*id).to_owned(), (*trigger).to_owned()))
            .collect()
    }

    fn settings() -> ShortcutsSettings {
        ShortcutsSettings {
            bindings: vec![
                ShortcutBinding {
                    action: ShortcutAction::VolumeUp,
                    accelerator: "PageUp".to_owned(),
                },
                ShortcutBinding {
                    action: ShortcutAction::Skip,
                    accelerator: "End".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn plan_builds_one_new_shortcut_per_binding() {
        let plan = RegistrationPlan::new(&settings());
        let shortcuts = plan.new_shortcuts();
        assert_eq!(shortcuts.len(), 2);
        assert_eq!(
            plan.action_for_id("volume_up-0"),
            Some(ShortcutAction::VolumeUp)
        );
        assert_eq!(plan.action_for_id("skip-1"), Some(ShortcutAction::Skip));
    }

    #[test]
    fn duplicate_actions_get_distinct_portal_ids() {
        let settings = ShortcutsSettings {
            bindings: vec![
                ShortcutBinding {
                    action: ShortcutAction::VolumeUp,
                    accelerator: "PageUp".to_owned(),
                },
                ShortcutBinding {
                    action: ShortcutAction::VolumeUp,
                    accelerator: "F12".to_owned(),
                },
            ],
        };
        let plan = RegistrationPlan::new(&settings);
        assert_eq!(plan.new_shortcuts().len(), 2);
        assert_eq!(
            plan.action_for_id("volume_up-0"),
            Some(ShortcutAction::VolumeUp)
        );
        assert_eq!(
            plan.action_for_id("volume_up-1"),
            Some(ShortcutAction::VolumeUp)
        );
    }

    #[test]
    fn a_full_portal_response_is_active() {
        let plan = RegistrationPlan::new(&settings());
        let status = plan.bound(&rows(&[("volume_up-0", "Page Up"), ("skip-1", "End")]));
        assert_eq!(status.state, ShortcutRuntimeState::Active);
        assert!(status.reason.is_none());
        assert_eq!(
            status.bindings[0].active_trigger.as_deref(),
            Some("Page Up")
        );
    }

    #[test]
    fn a_subset_is_partial_and_a_missing_binding_is_failed() {
        let plan = RegistrationPlan::new(&settings());
        let status = plan.bound(&rows(&[("volume_up-0", "Page Up")]));
        assert_eq!(status.state, ShortcutRuntimeState::Partial);
        assert_eq!(status.bindings[0].state, ShortcutBindingState::Registered);
        assert_eq!(status.bindings[1].state, ShortcutBindingState::Failed);
        assert!(status.bindings[1]
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("did not approve")));
    }

    #[test]
    fn an_empty_response_is_failed_with_a_backend_reason() {
        let plan = RegistrationPlan::new(&settings());
        let status = plan.bound(&[]);
        assert_eq!(status.state, ShortcutRuntimeState::Failed);
        assert!(status.reason.is_some());
        assert!(status
            .bindings
            .iter()
            .all(|binding| binding.state == ShortcutBindingState::Failed));
    }

    #[test]
    fn startup_failure_and_rejection_keep_per_binding_reasons() {
        let plan = RegistrationPlan::new(&settings());
        let unsupported = plan.unsupported("no portal");
        assert_eq!(unsupported.state, ShortcutRuntimeState::Unsupported);
        assert_eq!(
            unsupported.bindings[0].state,
            ShortcutBindingState::Unsupported
        );
        assert_eq!(unsupported.bindings[0].reason.as_deref(), Some("no portal"));

        let failed = plan.failed("the user cancelled");
        assert_eq!(failed.state, ShortcutRuntimeState::Failed);
        assert!(failed
            .bindings
            .iter()
            .all(|binding| binding.reason.as_deref() == Some("the user cancelled")));
    }

    #[test]
    fn changed_response_updates_the_active_trigger() {
        let plan = RegistrationPlan::new(&settings());
        let status = plan.changed(&rows(&[("volume_up-0", "Page Up"), ("skip-1", "F8")]));
        assert_eq!(status.state, ShortcutRuntimeState::Active);
        assert_eq!(status.bindings[1].active_trigger.as_deref(), Some("F8"));
    }
}
