use serde::{Deserialize, Serialize};
use specta::Type;

use super::UpdateError;

/// Where this installation gets its updates from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateChannel {
    /// Standalone installer: signed releases published by the project.
    Installer,
    /// Microsoft Store package.
    Store,
    /// This installation cannot update itself.
    Unsupported {
        /// Why, for logs and diagnostics.
        reason: String,
    },
}

/// What is known about an available update.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateInfo {
    /// New version, when the channel reports it. The Microsoft Store does not
    /// document which version its update object carries.
    pub version: Option<String>,
    /// Release notes as plain text.
    pub notes: Option<String>,
}

/// Step of the update flow. Each step carries only the data that exists then,
/// so a download without an update cannot be represented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AppUpdatePhase {
    /// Nothing has been checked yet.
    Idle,
    /// A check requested by the user is running.
    Checking,
    /// The last check found nothing newer.
    UpToDate,
    /// An update exists; nothing has been downloaded.
    Available {
        /// The update on offer.
        update: UpdateInfo,
    },
    /// The update is being downloaded.
    Downloading {
        /// The update being downloaded.
        update: UpdateInfo,
        /// Bytes received so far.
        #[specta(type = u32)]
        downloaded: u64,
        /// Full size in bytes, when the channel reports it.
        #[specta(type = Option<u32>)]
        total: Option<u64>,
    },
    /// The update is downloaded and waits for the user.
    ReadyToInstall {
        /// The downloaded update.
        update: UpdateInfo,
    },
    /// The installer is taking over; the app is about to close.
    Installing {
        /// The update being installed.
        update: UpdateInfo,
    },
}

/// Complete snapshot of the update flow.
///
/// `get_app_update_status` returns it and `app-update-status-changed` emits
/// every transition, so a main window recreated after a session renders the
/// current state without having seen the events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AppUpdateStatus {
    /// Where updates come from.
    pub channel: UpdateChannel,
    /// Version that is running now.
    pub current_version: String,
    /// Current step.
    pub phase: AppUpdatePhase,
    /// Failure of the last operation the user asked for. Cleared when the next
    /// one starts.
    pub last_error: Option<UpdateError>,
}

impl AppUpdateStatus {
    /// Builds the status of an app that has not checked for updates yet.
    #[must_use]
    pub fn idle(channel: UpdateChannel, current_version: impl Into<String>) -> Self {
        Self {
            channel,
            current_version: current_version.into(),
            phase: AppUpdatePhase::Idle,
            last_error: None,
        }
    }
}
