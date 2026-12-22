use gr_core::{
    ShortcutBackend, ShortcutBinding, ShortcutBindingState, ShortcutBindingStatus, ShortcutStatus,
    ShortcutsSettings,
};

/// The operating-system side of holding a key.
pub(super) trait KeyRegistrar {
    /// Takes the binding's key system-wide.
    fn register(&self, binding: &ShortcutBinding) -> Result<(), String>;
    /// Gives a key taken by [`Self::register`] back.
    fn unregister(&self, binding: &ShortcutBinding);
}

/// Which bindings are configured, and whether their keys are taken right now.
///
/// While released, no key is registered and every other program receives it
/// normally.
#[derive(Debug, Default)]
pub(super) struct ShortcutHold {
    settings: Option<ShortcutsSettings>,
    in_scope: bool,
    held: Vec<ShortcutBinding>,
}

impl ShortcutHold {
    /// Replaces the bindings and reports whether each one can be registered.
    ///
    /// Out of scope the keys are released again before returning, so a conflict
    /// with another program is known before the first session needs the key.
    pub(super) fn configure(
        &mut self,
        keys: &impl KeyRegistrar,
        settings: ShortcutsSettings,
    ) -> ShortcutStatus {
        self.release(keys);
        let status = self.take(keys, &settings);
        self.settings = Some(settings);
        if !self.in_scope {
            self.release(keys);
        }
        status
    }

    /// Takes or releases the configured keys. Returns the registration result
    /// when the keys were taken.
    pub(super) fn set_in_scope(
        &mut self,
        keys: &impl KeyRegistrar,
        in_scope: bool,
    ) -> Option<ShortcutStatus> {
        if self.in_scope == in_scope {
            return None;
        }
        self.in_scope = in_scope;
        if !in_scope {
            self.release(keys);
            return None;
        }
        let settings = self.settings.take()?;
        let status = self.take(keys, &settings);
        self.settings = Some(settings);
        Some(status)
    }

    fn take(&mut self, keys: &impl KeyRegistrar, settings: &ShortcutsSettings) -> ShortcutStatus {
        let mut bindings = Vec::with_capacity(settings.bindings.len());
        for binding in &settings.bindings {
            let accelerator = binding.accelerator.clone();
            bindings.push(match keys.register(binding) {
                Ok(()) => {
                    self.held.push(binding.clone());
                    ShortcutBindingStatus::registered(binding.action, accelerator, None)
                }
                Err(error) => ShortcutBindingStatus::new(
                    binding.action,
                    accelerator,
                    ShortcutBindingState::Failed,
                    Some(error),
                ),
            });
        }
        let all_failed = !bindings.is_empty() && self.held.is_empty();
        ShortcutStatus::with_reason(
            ShortcutBackend::Native,
            bindings,
            all_failed.then(|| {
                "no global shortcut could be registered; another application may own every accelerator"
                    .to_owned()
            }),
        )
    }

    fn release(&mut self, keys: &impl KeyRegistrar) {
        for binding in self.held.drain(..) {
            keys.unregister(&binding);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{ShortcutAction, ShortcutRuntimeState};
    use std::cell::RefCell;

    /// Keys taken from the rest of the system, with some owned by another program.
    #[derive(Default)]
    struct FakeKeys {
        taken: RefCell<Vec<String>>,
        foreign: RefCell<Vec<&'static str>>,
    }

    impl FakeKeys {
        fn taken(&self) -> Vec<String> {
            self.taken.borrow().clone()
        }
    }

    impl KeyRegistrar for FakeKeys {
        fn register(&self, binding: &ShortcutBinding) -> Result<(), String> {
            let key = &binding.accelerator;
            if self.foreign.borrow().contains(&key.as_str()) || self.taken.borrow().contains(key) {
                return Err("already registered".to_owned());
            }
            self.taken.borrow_mut().push(key.clone());
            Ok(())
        }

        fn unregister(&self, binding: &ShortcutBinding) {
            self.taken
                .borrow_mut()
                .retain(|key| *key != binding.accelerator);
        }
    }

    fn settings(skip: &str) -> ShortcutsSettings {
        ShortcutsSettings {
            bindings: vec![
                ShortcutBinding {
                    action: ShortcutAction::ShowSession,
                    accelerator: "Home".to_owned(),
                },
                ShortcutBinding {
                    action: ShortcutAction::Skip,
                    accelerator: skip.to_owned(),
                },
            ],
        }
    }

    #[test]
    fn an_idle_app_reports_its_shortcuts_without_holding_any_key() {
        let keys = FakeKeys::default();
        let status = ShortcutHold::default().configure(&keys, settings("End"));
        assert_eq!(status.state, ShortcutRuntimeState::Active);
        assert!(keys.taken().is_empty(), "other programs must get the keys");
    }

    #[test]
    fn keys_are_held_only_while_in_scope() {
        let keys = FakeKeys::default();
        let mut hold = ShortcutHold::default();
        hold.configure(&keys, settings("End"));

        assert!(hold.set_in_scope(&keys, true).is_some());
        assert_eq!(keys.taken(), ["Home", "End"]);
        assert!(hold.set_in_scope(&keys, true).is_none());

        hold.set_in_scope(&keys, false);
        assert!(keys.taken().is_empty());

        hold.set_in_scope(&keys, true);
        assert_eq!(keys.taken(), ["Home", "End"]);
    }

    #[test]
    fn rebinding_in_scope_releases_the_previous_key() {
        let keys = FakeKeys::default();
        let mut hold = ShortcutHold::default();
        hold.configure(&keys, settings("End"));
        hold.set_in_scope(&keys, true);

        hold.configure(&keys, settings("F9"));
        assert_eq!(keys.taken(), ["Home", "F9"]);
    }

    #[test]
    fn a_key_owned_by_another_program_is_reported_and_retried_on_return() {
        let keys = FakeKeys::default();
        keys.foreign.borrow_mut().push("End");
        let mut hold = ShortcutHold::default();
        let status = hold.configure(&keys, settings("End"));
        assert_eq!(status.state, ShortcutRuntimeState::Partial);

        keys.foreign.borrow_mut().clear();
        let status = hold
            .set_in_scope(&keys, true)
            .expect("taking the keys reports a fresh result");
        assert_eq!(status.state, ShortcutRuntimeState::Active);
    }

    #[test]
    fn every_key_owned_elsewhere_carries_a_backend_reason() {
        let keys = FakeKeys::default();
        keys.foreign.borrow_mut().extend(["Home", "End"]);
        let status = ShortcutHold::default().configure(&keys, settings("End"));
        assert_eq!(status.state, ShortcutRuntimeState::Failed);
        assert!(status.reason.is_some());
    }
}
