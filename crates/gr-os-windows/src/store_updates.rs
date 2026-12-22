//! App updates of a Microsoft Store (MSIX) install, through `StoreContext`.
//!
//! `unsafe` is needed to attach Store prompts to the app window
//! (`IInitializeWithWindow`) and to ask Windows to reopen the app
//! (`RegisterApplicationRestart`).
#![allow(unsafe_code)]

use std::fmt;
use std::future::IntoFuture;
use std::sync::Arc;

use async_trait::async_trait;
use gr_core::{
    DownloadProgress, PromptWindow, UpdateError, UpdateErrorKind, UpdateInfo, UpdateProgress,
    UpdateSource,
};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};
use windows::core::{Interface, PCWSTR};
use windows::ApplicationModel::{Package, PackageVersion};
use windows::Services::Store::{
    StoreContext, StorePackageUpdate, StorePackageUpdateResult, StorePackageUpdateState,
    StorePackageUpdateStatus,
};
use windows::Win32::Foundation::{HWND, WIN32_ERROR};
use windows::Win32::System::Recovery::{
    RegisterApplicationRestart, RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT,
};
use windows::Win32::UI::Shell::IInitializeWithWindow;
use windows_collections::IIterable;
use windows_future::{AsyncOperationProgressHandler, IAsyncOperationWithProgress};

type StoreUpdates = IIterable<StorePackageUpdate>;
type StoreRequest = IAsyncOperationWithProgress<StorePackageUpdateResult, StorePackageUpdateStatus>;

/// Updates the package through the Microsoft Store.
///
/// The Store asks the user for permission itself and closes the app to install.
pub struct StoreUpdateSource {
    window: Arc<dyn PromptWindow>,
    /// Updates found by the last check; empty when there were none.
    pending: Mutex<Vec<StorePackageUpdate>>,
}

impl fmt::Debug for StoreUpdateSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreUpdateSource").finish_non_exhaustive()
    }
}

impl StoreUpdateSource {
    /// Creates the source. Store prompts attach to `window`.
    #[must_use]
    pub fn new(window: Arc<dyn PromptWindow>) -> Self {
        Self {
            window,
            pending: Mutex::new(Vec::new()),
        }
    }

    /// Starts a Store request on the UI thread, which its prompts require, and
    /// waits for it on the calling task.
    async fn request(
        &self,
        start: fn(&StoreContext, &StoreUpdates) -> windows::core::Result<StoreRequest>,
        progress: Option<&dyn UpdateProgress>,
    ) -> Result<(), UpdateError> {
        let updates = self.pending.lock().clone();
        let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
        let (started_tx, started_rx) = oneshot::channel();
        self.window.run_with_handle(Box::new(move |handle| {
            let request = attached_context(handle).and_then(|context| {
                let updates = updates.into_iter().map(Some).collect::<Vec<_>>();
                let request = start(&context, &updates.into())?;
                request.SetProgress(&AsyncOperationProgressHandler::new(
                    move |_, status: windows::core::Ref<'_, StorePackageUpdateStatus>| {
                        // The receiver is gone once the request has finished.
                        let _ = progress_tx.send(download_progress(&status));
                        Ok(())
                    },
                ))?;
                Ok(request)
            });
            let _ = started_tx.send(request);
        }))?;
        let request = started_rx
            .await
            .map_err(|_| UpdateError::new(UpdateErrorKind::Other, "the app window closed"))?
            .map_err(|error| store_error(&error))?;

        let mut finished = request.into_future();
        let result = loop {
            tokio::select! {
                result = &mut finished => break result,
                Some(step) = progress_rx.recv() => {
                    if let Some(progress) = progress {
                        progress.report(step);
                    }
                }
            }
        };
        let state = result
            .and_then(|result| result.OverallState())
            .map_err(|error| store_error(&error))?;
        request_outcome(state)
    }
}

#[async_trait]
impl UpdateSource for StoreUpdateSource {
    async fn check(&self) -> Result<Option<UpdateInfo>, UpdateError> {
        let updates: Vec<StorePackageUpdate> = StoreContext::GetDefault()
            .and_then(|context| context.GetAppAndOptionalStorePackageUpdatesAsync())
            .map_err(|error| store_error(&error))?
            .await
            .map_err(|error| store_error(&error))?
            .into_iter()
            .collect();
        let info = updates.first().map(|update| UpdateInfo {
            version: new_version(update),
            ..UpdateInfo::default()
        });
        *self.pending.lock() = updates;
        Ok(info)
    }

    async fn download(&self, progress: &dyn UpdateProgress) -> Result<(), UpdateError> {
        self.request(
            |context, updates| context.RequestDownloadStorePackageUpdatesAsync(updates),
            Some(progress),
        )
        .await
    }

    async fn install(&self) -> Result<(), UpdateError> {
        // SAFETY: a null command line is documented as "no arguments"; nothing is retained.
        let registered = unsafe {
            RegisterApplicationRestart(
                PCWSTR::null(),
                RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT,
            )
        };
        if let Err(error) = registered {
            tracing::warn!(%error, "Windows will not reopen the app after the update");
        }
        // Packages that are already downloaded are only installed by this call.
        self.request(
            |context, updates| context.RequestDownloadAndInstallStorePackageUpdatesAsync(updates),
            None,
        )
        .await
    }
}

/// A desktop app must name the window that owns Store prompts.
fn attached_context(handle: isize) -> windows::core::Result<StoreContext> {
    let context = StoreContext::GetDefault()?;
    let owner: IInitializeWithWindow = context.cast()?;
    // SAFETY: `handle` is the live main window, passed on its own UI thread.
    unsafe { owner.Initialize(HWND(handle as *mut _))? };
    Ok(context)
}

/// The version on offer, if the Store reports one. Microsoft does not document
/// whether the update object carries the new or the installed version, so it is
/// trusted only when it is newer than the running package.
fn new_version(update: &StorePackageUpdate) -> Option<String> {
    let offered = update.Package().ok()?.Id().ok()?.Version().ok()?;
    let running = Package::Current().ok()?.Id().ok()?.Version().ok()?;
    newer_version(offered, running)
}

fn newer_version(offered: PackageVersion, running: PackageVersion) -> Option<String> {
    let order = |v: PackageVersion| (v.Major, v.Minor, v.Build, v.Revision);
    (order(offered) > order(running))
        .then(|| format!("{}.{}.{}", offered.Major, offered.Minor, offered.Build))
}

fn download_progress(status: &StorePackageUpdateStatus) -> DownloadProgress {
    DownloadProgress {
        downloaded: status.PackageBytesDownloaded,
        total: (status.PackageDownloadSizeInBytes > 0).then_some(status.PackageDownloadSizeInBytes),
    }
}

fn request_outcome(state: StorePackageUpdateState) -> Result<(), UpdateError> {
    let (kind, detail) = match state {
        StorePackageUpdateState::Completed => return Ok(()),
        StorePackageUpdateState::Canceled => {
            (UpdateErrorKind::Cancelled, "the Store request was declined")
        }
        StorePackageUpdateState::ErrorWiFiRecommended
        | StorePackageUpdateState::ErrorWiFiRequired => (
            UpdateErrorKind::Network,
            "the Store wants a Wi-Fi connection for this download",
        ),
        StorePackageUpdateState::ErrorLowBattery => (
            UpdateErrorKind::Other,
            "the battery is too low to install the update",
        ),
        other => {
            return Err(UpdateError::new(
                UpdateErrorKind::Other,
                format!("the Store finished in state {}", other.0),
            ))
        }
    };
    Err(UpdateError::new(kind, detail))
}

fn store_error(error: &windows::core::Error) -> UpdateError {
    let kind = if is_network_error(error) {
        UpdateErrorKind::Network
    } else {
        UpdateErrorKind::Other
    };
    UpdateError::new(kind, error.to_string())
}

/// WinINet errors (12001-12175) wrapped as Win32 `HRESULT`s.
fn is_network_error(error: &windows::core::Error) -> bool {
    WIN32_ERROR::from_error(error).is_some_and(|code| (12_001..=12_175).contains(&code.0))
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

    use super::*;

    fn version(major: u16, minor: u16, build: u16) -> PackageVersion {
        PackageVersion {
            Major: major,
            Minor: minor,
            Build: build,
            Revision: 0,
        }
    }

    #[test]
    fn only_a_newer_package_version_is_shown() {
        assert_eq!(
            newer_version(version(2, 10, 0), version(2, 9, 1)),
            Some("2.10.0".to_owned())
        );
        assert_eq!(newer_version(version(2, 1, 0), version(2, 1, 0)), None);
    }

    #[test]
    fn a_declined_store_prompt_is_a_cancellation() {
        let kind = |state| request_outcome(state).unwrap_err().kind;

        assert!(request_outcome(StorePackageUpdateState::Completed).is_ok());
        assert_eq!(
            kind(StorePackageUpdateState::Canceled),
            UpdateErrorKind::Cancelled
        );
        assert_eq!(
            kind(StorePackageUpdateState::ErrorWiFiRequired),
            UpdateErrorKind::Network
        );
        assert_eq!(
            kind(StorePackageUpdateState::OtherError),
            UpdateErrorKind::Other
        );
    }

    #[test]
    fn being_offline_is_a_network_error() {
        const ERROR_INTERNET_NAME_NOT_RESOLVED: WIN32_ERROR = WIN32_ERROR(12_007);
        assert!(is_network_error(&ERROR_INTERNET_NAME_NOT_RESOLVED.into()));
        assert!(!is_network_error(&ERROR_ACCESS_DENIED.into()));
    }

    #[test]
    fn an_unknown_download_size_stays_unknown() {
        let status = StorePackageUpdateStatus {
            PackageBytesDownloaded: 5,
            ..StorePackageUpdateStatus::default()
        };
        assert_eq!(
            download_progress(&status),
            DownloadProgress {
                downloaded: 5,
                total: None
            }
        );
    }
}
