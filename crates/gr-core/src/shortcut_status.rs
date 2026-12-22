use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::{ShortcutAction, ShortcutsSettings};

/// The transport that currently owns global shortcut registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutBackend {
    /// The native `tauri-plugin-global-shortcut` / `global-hotkey` backend.
    ///
    /// On Linux this is the X11 path; on Windows and macOS it is the existing
    /// platform plugin path.
    Native,
    /// The XDG desktop-portal `org.freedesktop.portal.GlobalShortcuts`
    /// backend, used on Wayland and inside a Flatpak sandbox where X11 is not
    /// the real session.
    Portal,
    /// No global shortcut backend is available in this session.
    Unsupported,
}

/// Lifecycle state of the whole shortcut registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutRuntimeState {
    /// Registration is in progress or the desktop portal is waiting for the
    /// user to approve the shortcut list.
    Pending,
    /// Every requested binding was accepted by the system.
    Active,
    /// Some bindings are registered and at least one failed or was rejected.
    Partial,
    /// No binding is registered.
    Failed,
    /// The platform has no shortcut transport this session.
    Unsupported,
}

/// State of one [`crate::ShortcutBinding`](crate::settings::ShortcutBinding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutBindingState {
    /// Registration has not completed yet.
    Pending,
    /// The system accepted the accelerator.
    ///
    /// The native backend holds it only while a session is in scope; the
    /// portal keeps it bound for as long as the app runs.
    Registered,
    /// Registration was attempted but failed or the user/portal rejected it.
    Failed,
    /// This session has no backend that could register the binding.
    Unsupported,
}

/// Per-binding registration result, including the reason a binding is not
/// active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ShortcutBindingStatus {
    /// Action this binding triggers.
    pub action: ShortcutAction,
    /// Accelerator requested by the persisted settings.
    pub accelerator: String,
    /// Current registration state.
    pub state: ShortcutBindingState,
    /// Trigger description the desktop portal reports after binding.
    ///
    /// The portal may let the user choose a different trigger than the
    /// requested accelerator; this is the user-facing description of the
    /// active one. `None` for the native backend and while not registered.
    pub active_trigger: Option<String>,
    /// Human-readable failure reason when `state` is `failed`/`unsupported`.
    pub reason: Option<String>,
}

impl ShortcutBindingStatus {
    /// Builds one binding status with no portal trigger description.
    #[must_use]
    pub fn new(
        action: ShortcutAction,
        accelerator: impl Into<String>,
        state: ShortcutBindingState,
        reason: Option<String>,
    ) -> Self {
        Self {
            action,
            accelerator: accelerator.into(),
            state,
            active_trigger: None,
            reason,
        }
    }

    /// Builds one binding status carrying the portal's trigger description.
    #[must_use]
    pub fn registered(
        action: ShortcutAction,
        accelerator: impl Into<String>,
        active_trigger: Option<String>,
    ) -> Self {
        Self {
            action,
            accelerator: accelerator.into(),
            state: ShortcutBindingState::Registered,
            active_trigger,
            reason: None,
        }
    }
}

/// Queryable runtime status for every configured global shortcut.
///
/// The backend reports this through `get_shortcut_status` and emits
/// `shortcuts-status-changed` whenever a registration attempt finishes, a
/// portal user changes a binding, or the portal disappears. The frontend uses
/// it instead of reading `DISPLAY`/`WAYLAND_DISPLAY` itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ShortcutStatus {
    /// Transport that owns registration this session.
    pub backend: ShortcutBackend,
    /// Aggregate state derived from `bindings`.
    pub state: ShortcutRuntimeState,
    /// Backend-wide failure/unsupported explanation.
    pub reason: Option<String>,
    /// One status per persisted binding, in settings order.
    pub bindings: Vec<ShortcutBindingStatus>,
}

impl ShortcutStatus {
    /// Status before a backend has attempted registration.
    #[must_use]
    pub fn pending(backend: ShortcutBackend, settings: &ShortcutsSettings) -> Self {
        Self::with_bindings(
            backend,
            settings,
            ShortcutBindingState::Pending,
            Some("shortcut registration has not finished yet".to_owned()),
        )
    }

    /// Status for one binding state applied to every persisted binding.
    #[must_use]
    pub fn all(
        backend: ShortcutBackend,
        settings: &ShortcutsSettings,
        state: ShortcutBindingState,
        reason: Option<String>,
    ) -> Self {
        Self::with_bindings(backend, settings, state, reason)
    }

    /// Status built from explicit per-binding results.
    ///
    /// The aggregate state is derived so it can never disagree with the
    /// individual rows the UI renders.
    #[must_use]
    pub fn from_bindings(backend: ShortcutBackend, bindings: Vec<ShortcutBindingStatus>) -> Self {
        let state = aggregate_state(&bindings);
        Self {
            backend,
            state,
            reason: None,
            bindings,
        }
    }

    /// Status with an explicit backend-wide reason and derived aggregate state.
    #[must_use]
    pub fn with_reason(
        backend: ShortcutBackend,
        bindings: Vec<ShortcutBindingStatus>,
        reason: Option<String>,
    ) -> Self {
        let state = aggregate_state(&bindings);
        Self {
            backend,
            state,
            reason,
            bindings,
        }
    }

    fn with_bindings(
        backend: ShortcutBackend,
        settings: &ShortcutsSettings,
        state: ShortcutBindingState,
        reason: Option<String>,
    ) -> Self {
        let bindings = settings
            .bindings
            .iter()
            .map(|binding| {
                ShortcutBindingStatus::new(
                    binding.action,
                    binding.accelerator.clone(),
                    state,
                    reason.clone(),
                )
            })
            .collect();
        Self {
            backend,
            state: match state {
                ShortcutBindingState::Pending => ShortcutRuntimeState::Pending,
                ShortcutBindingState::Registered => ShortcutRuntimeState::Active,
                ShortcutBindingState::Failed => ShortcutRuntimeState::Failed,
                ShortcutBindingState::Unsupported => ShortcutRuntimeState::Unsupported,
            },
            reason,
            bindings,
        }
    }
}

fn aggregate_state(bindings: &[ShortcutBindingStatus]) -> ShortcutRuntimeState {
    if bindings.is_empty() {
        // Nothing configured is not a failure: there is simply nothing to
        // register. A settings list is normally backfilled before this point.
        return ShortcutRuntimeState::Active;
    }
    if bindings
        .iter()
        .any(|binding| binding.state == ShortcutBindingState::Pending)
    {
        return ShortcutRuntimeState::Pending;
    }
    let registered = bindings
        .iter()
        .filter(|binding| binding.state == ShortcutBindingState::Registered)
        .count();
    if registered == bindings.len() {
        ShortcutRuntimeState::Active
    } else if registered > 0 {
        ShortcutRuntimeState::Partial
    } else if bindings
        .iter()
        .all(|binding| binding.state == ShortcutBindingState::Unsupported)
    {
        ShortcutRuntimeState::Unsupported
    } else {
        ShortcutRuntimeState::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(accelerators: &[(ShortcutAction, &str)]) -> ShortcutsSettings {
        ShortcutsSettings {
            bindings: accelerators
                .iter()
                .map(|(action, accelerator)| crate::settings::ShortcutBinding {
                    action: *action,
                    accelerator: (*accelerator).to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn pending_status_covers_every_binding() {
        let settings = settings(&[
            (ShortcutAction::VolumeUp, "PageUp"),
            (ShortcutAction::Skip, "End"),
        ]);
        let status = ShortcutStatus::pending(ShortcutBackend::Portal, &settings);
        assert_eq!(status.state, ShortcutRuntimeState::Pending);
        assert_eq!(status.bindings.len(), 2);
        assert!(status
            .bindings
            .iter()
            .all(|binding| binding.state == ShortcutBindingState::Pending));
    }

    #[test]
    fn aggregate_state_distinguishes_active_partial_failed_and_unsupported() {
        let registered = [
            ShortcutBindingStatus::registered(ShortcutAction::VolumeUp, "PageUp", None),
            ShortcutBindingStatus::registered(ShortcutAction::Skip, "End", None),
        ];
        assert_eq!(
            ShortcutStatus::from_bindings(ShortcutBackend::Native, registered.to_vec()).state,
            ShortcutRuntimeState::Active
        );

        let partial = [
            ShortcutBindingStatus::registered(ShortcutAction::VolumeUp, "PageUp", None),
            ShortcutBindingStatus::new(
                ShortcutAction::Skip,
                "End",
                ShortcutBindingState::Failed,
                Some("taken".to_owned()),
            ),
        ];
        assert_eq!(
            ShortcutStatus::from_bindings(ShortcutBackend::Portal, partial.to_vec()).state,
            ShortcutRuntimeState::Partial
        );

        let failed = [ShortcutBindingStatus::new(
            ShortcutAction::Skip,
            "End",
            ShortcutBindingState::Failed,
            Some("taken".to_owned()),
        )];
        assert_eq!(
            ShortcutStatus::from_bindings(ShortcutBackend::Portal, failed.to_vec()).state,
            ShortcutRuntimeState::Failed
        );

        let unsupported = [ShortcutBindingStatus::new(
            ShortcutAction::Skip,
            "End",
            ShortcutBindingState::Unsupported,
            Some("no portal".to_owned()),
        )];
        assert_eq!(
            ShortcutStatus::from_bindings(ShortcutBackend::Portal, unsupported.to_vec()).state,
            ShortcutRuntimeState::Unsupported
        );
    }

    #[test]
    fn pending_wins_over_earlier_results_until_every_row_settles() {
        let bindings = [
            ShortcutBindingStatus::registered(ShortcutAction::VolumeUp, "PageUp", None),
            ShortcutBindingStatus::new(
                ShortcutAction::Skip,
                "End",
                ShortcutBindingState::Pending,
                Some("waiting".to_owned()),
            ),
        ];
        assert_eq!(
            ShortcutStatus::from_bindings(ShortcutBackend::Portal, bindings.to_vec()).state,
            ShortcutRuntimeState::Pending
        );
    }
}
