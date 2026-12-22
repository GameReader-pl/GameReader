use serde::{Deserialize, Serialize};
use specta::Type;

/// Operational state of the external overlay.
///
/// This is separate from [`crate::PlatformCapabilities::external_overlay_supported`]:
/// a supported overlay can still fail to start, lose its portal geometry, or
/// be unavailable for the current session. The frontend reads this state (and
/// the accompanying reason) instead of treating the capability flag as proof
/// that an overlay action succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OverlayRuntimeState {
    /// The overlay is available for the active session but is not shown.
    Idle,
    /// The overlay window is currently shown.
    Visible,
    /// The platform has no external overlay transport in this session.
    Unavailable,
    /// An overlay action failed. `reason` explains what failed and
    /// `recovery` names the available next step.
    Failed,
}

/// The next action the frontend can offer after an overlay failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OverlayRecoveryAction {
    /// Retry the overlay action after the transient failure has cleared.
    Retry,
    /// Open the portal source picker and choose a monitor source. Window and
    /// virtual sources cannot be placed by the overlay, and a compositor/x11
    /// coordinate mismatch is only resolvable by choosing another monitor.
    SelectMonitorSource,
}

/// Snapshot of the external overlay's operational state.
///
/// `get_overlay_status` returns this value and `overlay-status-changed` emits
/// every transition. A session that recreates the main window can recover the
/// latest failure from the snapshot instead of relying on a toast that was
/// shown while the webview did not exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct OverlayOperationalStatus {
    /// Current state.
    pub state: OverlayRuntimeState,
    /// Human-readable failure/unavailability reason.
    pub reason: Option<String>,
    /// Recovery action for [`OverlayRuntimeState::Failed`].
    pub recovery: Option<OverlayRecoveryAction>,
}

impl OverlayOperationalStatus {
    /// Builds a status with no reason or recovery action.
    #[must_use]
    pub const fn new(state: OverlayRuntimeState) -> Self {
        Self {
            state,
            reason: None,
            recovery: None,
        }
    }

    /// Builds a failed status carrying the user-facing reason and recovery.
    #[must_use]
    pub fn failed(reason: impl Into<String>, recovery: OverlayRecoveryAction) -> Self {
        Self {
            state: OverlayRuntimeState::Failed,
            reason: Some(reason.into()),
            recovery: Some(recovery),
        }
    }

    /// Builds an unavailable status carrying the capability reason.
    #[must_use]
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            state: OverlayRuntimeState::Unavailable,
            reason: Some(reason.into()),
            recovery: None,
        }
    }
}

/// Observer for operational overlay status transitions.
///
/// `gr-overlay` publishes every state change through this port; the composition
/// root forwards it to the frontend command/event pair. Keeping the port here
/// lets the orchestrator stay Tauri-free.
pub trait OverlayStatusSink: Send + Sync {
    /// Replaces the retained status with `status`.
    fn publish(&self, status: OverlayOperationalStatus);
}
