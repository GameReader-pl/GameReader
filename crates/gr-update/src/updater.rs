use std::fmt;
use std::sync::Arc;

use gr_core::{
    AppUpdatePhase, AppUpdateStatus, InstallGate, UpdateChannel, UpdateSource, UpdateStatusSink,
};
use tokio::sync::Mutex;

use crate::progress::ProgressPublisher;
use crate::status_cell::StatusCell;

/// Who asked for a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTrigger {
    /// The schedule. Runs unseen: only a found update changes what is shown.
    Automatic,
    /// The user. Progress and failures are shown.
    Manual,
}

/// Everything an updatable installation needs.
pub struct AppUpdaterDeps {
    /// Channel reported to the frontend.
    pub channel: UpdateChannel,
    /// Version that is running now.
    pub current_version: String,
    /// Delivers the updates.
    pub source: Arc<dyn UpdateSource>,
    /// Refuses an installation while the app is in use.
    pub gate: Arc<dyn InstallGate>,
    /// Receives every status transition.
    pub sink: Arc<dyn UpdateStatusSink>,
}

impl fmt::Debug for AppUpdaterDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppUpdaterDeps")
            .field("channel", &self.channel)
            .field("current_version", &self.current_version)
            .finish_non_exhaustive()
    }
}

struct Backend {
    source: Arc<dyn UpdateSource>,
    gate: Arc<dyn InstallGate>,
}

/// The update flow of the running app.
///
/// Operations run one at a time and are ignored when the current step does not
/// allow them. They report through the status instead of a return value, so a
/// caller and a recreated window always see the same thing.
pub struct AppUpdater {
    status: StatusCell,
    backend: Option<Backend>,
    operation: Mutex<()>,
}

impl fmt::Debug for AppUpdater {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppUpdater")
            .field("status", &self.status.get())
            .finish_non_exhaustive()
    }
}

impl AppUpdater {
    /// Creates the updater of an installation that can update itself.
    #[must_use]
    pub fn new(deps: AppUpdaterDeps) -> Self {
        let status = AppUpdateStatus::idle(deps.channel, deps.current_version);
        Self {
            status: StatusCell::new(status, deps.sink),
            backend: Some(Backend {
                source: deps.source,
                gate: deps.gate,
            }),
            operation: Mutex::new(()),
        }
    }

    /// Creates the updater of an installation that cannot update itself. Every
    /// operation is a no-op and the status says why.
    #[must_use]
    pub fn unsupported(reason: impl Into<String>, current_version: impl Into<String>) -> Self {
        struct NoSink;
        impl UpdateStatusSink for NoSink {
            fn publish(&self, _status: &AppUpdateStatus) {}
        }

        let channel = UpdateChannel::Unsupported {
            reason: reason.into(),
        };
        Self {
            status: StatusCell::new(
                AppUpdateStatus::idle(channel, current_version),
                Arc::new(NoSink),
            ),
            backend: None,
            operation: Mutex::new(()),
        }
    }

    /// Whether this installation can update itself.
    #[must_use]
    pub fn is_supported(&self) -> bool {
        self.backend.is_some()
    }

    /// Returns the current status.
    #[must_use]
    pub fn status(&self) -> AppUpdateStatus {
        self.status.get()
    }

    /// Looks for a newer version.
    ///
    /// Ignored once an update is downloaded: there is already something to
    /// install, and replacing it would throw the download away. A failed check
    /// keeps an update found earlier.
    pub async fn check(&self, trigger: CheckTrigger) {
        let Some(backend) = &self.backend else {
            return;
        };
        let _operation = self.operation.lock().await;
        self.run_check(backend, trigger).await;
    }

    /// Checks on behalf of the operation that holds the lock.
    async fn run_check(&self, backend: &Backend, trigger: CheckTrigger) {
        let previous = self.status.get();
        if !matches!(
            previous.phase,
            AppUpdatePhase::Idle | AppUpdatePhase::UpToDate | AppUpdatePhase::Available { .. }
        ) {
            tracing::debug!(phase = ?previous.phase, "ignored an update check");
            return;
        }

        if trigger == CheckTrigger::Manual {
            self.status.set(AppUpdatePhase::Checking, None);
        }
        match backend.source.check().await {
            Ok(Some(update)) => {
                tracing::info!(version = ?update.version, "app update available");
                self.status.set(AppUpdatePhase::Available { update }, None);
            }
            Ok(None) => {
                tracing::debug!("no app update available");
                self.status.set(AppUpdatePhase::UpToDate, None);
            }
            Err(error) => {
                tracing::warn!(kind = ?error.kind, %error, ?trigger, "update check failed");
                if trigger == CheckTrigger::Manual {
                    self.status.set(previous.phase, Some(error));
                }
            }
        }
    }

    /// Downloads the available update. A failure returns to the offer.
    pub async fn download(&self) {
        let Some(backend) = &self.backend else {
            return;
        };
        let _operation = self.operation.lock().await;
        let phase = self.status.get().phase;
        let AppUpdatePhase::Available { update } = phase else {
            tracing::debug!(?phase, "ignored an update download");
            return;
        };

        tracing::info!(version = ?update.version, "downloading app update");
        self.status.set(
            AppUpdatePhase::Downloading {
                update: update.clone(),
                downloaded: 0,
                total: None,
            },
            None,
        );
        let progress = ProgressPublisher::new(&self.status);
        match backend.source.download(&progress).await {
            Ok(()) => {
                tracing::info!("app update downloaded");
                self.status
                    .set(AppUpdatePhase::ReadyToInstall { update }, None);
            }
            Err(error) => {
                tracing::warn!(kind = ?error.kind, %error, "update download failed");
                self.status
                    .set(AppUpdatePhase::Available { update }, Some(error));
            }
        }
    }

    /// Installs the downloaded update. The process usually ends inside this
    /// call; a refusal or failure keeps the download for another attempt. If
    /// the source succeeds without closing the app, a new check finds out
    /// whether there is still something to install.
    pub async fn install(&self) {
        let Some(backend) = &self.backend else {
            return;
        };
        let _operation = self.operation.lock().await;
        let phase = self.status.get().phase;
        let AppUpdatePhase::ReadyToInstall { update } = phase else {
            tracing::debug!(?phase, "ignored an update installation");
            return;
        };

        let result = match backend.gate.acquire().await {
            Ok(_permit) => {
                tracing::info!(version = ?update.version, "installing app update");
                self.status.set(
                    AppUpdatePhase::Installing {
                        update: update.clone(),
                    },
                    None,
                );
                backend.source.install().await
            }
            Err(refusal) => Err(refusal),
        };
        match result {
            Ok(()) => {
                tracing::info!("the update was installed without closing the app");
                self.status.set(AppUpdatePhase::Idle, None);
                self.run_check(backend, CheckTrigger::Manual).await;
            }
            Err(error) => {
                tracing::warn!(kind = ?error.kind, %error, "update installation did not start");
                self.status
                    .set(AppUpdatePhase::ReadyToInstall { update }, Some(error));
            }
        }
    }
}
