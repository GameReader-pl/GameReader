use async_trait::async_trait;

use super::{AppUpdateStatus, UpdateError, UpdateInfo};

/// Bytes received by a running download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Bytes received so far.
    pub downloaded: u64,
    /// Full size, when the channel reports it.
    pub total: Option<u64>,
}

/// Observer of a running download.
pub trait UpdateProgress: Send + Sync {
    /// Reports cumulative progress. May be called from any thread.
    fn report(&self, progress: DownloadProgress);
}

/// One way of delivering app updates.
///
/// Implemented once per channel. A source remembers the update its last
/// [`check`](Self::check) found; callers drive the steps in order and never
/// run two at the same time (`gr_update::AppUpdater` guarantees both).
#[async_trait]
pub trait UpdateSource: Send + Sync {
    /// Looks for a newer version. Never downloads anything.
    ///
    /// # Errors
    ///
    /// Returns why the channel could not be asked.
    async fn check(&self) -> Result<Option<UpdateInfo>, UpdateError>;

    /// Downloads and verifies the update found by the last check.
    ///
    /// # Errors
    ///
    /// Returns why the package could not be fetched or trusted.
    async fn download(&self, progress: &dyn UpdateProgress) -> Result<(), UpdateError>;

    /// Installs the downloaded update. On success the process usually ends
    /// before this returns; otherwise the caller has to check again. After a
    /// failure it can be called again without another download.
    ///
    /// # Errors
    ///
    /// Returns why the installer did not start, including a declined prompt.
    async fn install(&self) -> Result<(), UpdateError>;
}

/// Held for the whole installation. Dropping it lifts the block.
pub type InstallPermit<'a> = Box<dyn Send + 'a>;

/// Decides whether the app may be closed for an installation now.
#[async_trait]
pub trait InstallGate: Send + Sync {
    /// Blocks work an installation would interrupt, or refuses.
    ///
    /// # Errors
    ///
    /// Returns the [`UpdateErrorKind`](super::UpdateErrorKind) of what is
    /// running, such as a game session.
    async fn acquire(&self) -> Result<InstallPermit<'_>, UpdateError>;
}

/// The app window that system update prompts belong to.
pub trait PromptWindow: Send + Sync {
    /// Runs `task` on the UI thread with the native window handle.
    ///
    /// # Errors
    ///
    /// Returns an error when the window does not exist.
    fn run_with_handle(&self, task: Box<dyn FnOnce(isize) + Send>) -> Result<(), UpdateError>;
}

/// Observer of update status transitions.
pub trait UpdateStatusSink: Send + Sync {
    /// Receives each new status, in order. Must not call back into the updater.
    fn publish(&self, status: &AppUpdateStatus);
}
