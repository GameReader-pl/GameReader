use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use gr_core::{
    DownloadProgress, UpdateError, UpdateErrorKind, UpdateInfo, UpdateProgress, UpdateSource,
};
use parking_lot::Mutex;
use tauri::{async_runtime, AppHandle};
use tauri_plugin_updater::{Error as PluginError, Update, UpdaterExt};

/// Limit for the whole release lookup.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Limit for a stalled transfer. A slow download may take as long as it needs.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// `ShellExecuteW` reports a declined UAC prompt as either of these.
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_CANCELLED: i32 = 1223;

/// Updates a standalone installation with signed releases, through
/// `tauri-plugin-updater`.
pub(super) struct InstallerUpdateSource {
    app: AppHandle,
    pending: Mutex<Option<PendingUpdate>>,
}

#[derive(Clone)]
struct PendingUpdate {
    update: Update,
    /// The verified installer, once downloaded. Kept on disk: it may wait for
    /// hours while a game runs. Windows deletes the file with its last handle,
    /// also when the plugin ends the process.
    installer: Option<Arc<File>>,
}

impl InstallerUpdateSource {
    /// Registers the plugin. Done here and not for every build because it
    /// refuses to load without its `plugins.updater` configuration.
    pub(super) fn new(app: AppHandle) -> tauri::Result<Self> {
        app.plugin(tauri_plugin_updater::Builder::new().build())?;
        Ok(Self {
            app,
            pending: Mutex::new(None),
        })
    }

    fn pending(&self) -> Result<PendingUpdate, UpdateError> {
        self.pending
            .lock()
            .clone()
            .ok_or_else(|| UpdateError::new(UpdateErrorKind::Other, "no update was found yet"))
    }

    fn set_pending(&self, pending: Option<PendingUpdate>) {
        *self.pending.lock() = pending;
    }
}

#[async_trait]
impl UpdateSource for InstallerUpdateSource {
    async fn check(&self) -> Result<Option<UpdateInfo>, UpdateError> {
        let found = self
            .app
            .updater_builder()
            .timeout(CHECK_TIMEOUT)
            .configure_client(|client| client.read_timeout(READ_TIMEOUT))
            // Runs before the UAC prompt. The default hook removes the tray icon
            // and hides the window there, which would leave a running app nobody
            // can reach once the prompt is declined.
            .on_before_exit(|| tracing::info!("starting the update installer"))
            .build()
            .map_err(|error| plugin_error(&error))?
            .check()
            .await
            .map_err(|error| plugin_error(&error))?;
        let info = found.as_ref().map(|update| UpdateInfo {
            version: Some(update.version.clone()),
            notes: update.body.clone(),
        });
        self.set_pending(found.map(|update| PendingUpdate {
            update,
            installer: None,
        }));
        Ok(info)
    }

    async fn download(&self, progress: &dyn UpdateProgress) -> Result<(), UpdateError> {
        let PendingUpdate { update, .. } = self.pending()?;
        let mut downloaded = 0;
        let installer = update
            .download(
                |chunk, total| {
                    downloaded += chunk as u64;
                    progress.report(DownloadProgress { downloaded, total });
                },
                || {},
            )
            .await
            .map_err(|error| plugin_error(&error))?;
        let installer = async_runtime::spawn_blocking(move || store_installer(&installer))
            .await
            .map_err(other_error)?
            .map_err(other_error)?;
        self.set_pending(Some(PendingUpdate {
            update,
            installer: Some(Arc::new(installer)),
        }));
        Ok(())
    }

    async fn install(&self) -> Result<(), UpdateError> {
        let PendingUpdate { update, installer } = self.pending()?;
        let installer = installer.ok_or_else(|| {
            UpdateError::new(UpdateErrorKind::Other, "the update was not downloaded")
        })?;
        // Waits for the UAC prompt, then ends the process.
        async_runtime::spawn_blocking(move || {
            let installer = load_installer(&installer).map_err(other_error)?;
            update
                .install(installer)
                .map_err(|error| install_error(&error))
        })
        .await
        .map_err(other_error)?
    }
}

fn store_installer(bytes: &[u8]) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(bytes)?;
    Ok(file)
}

/// Reads the whole file. Works repeatedly, for another attempt after a declined
/// prompt. The plugin checks the signature again before it runs the bytes.
fn load_installer(mut file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn other_error(error: impl ToString) -> UpdateError {
    UpdateError::new(UpdateErrorKind::Other, error.to_string())
}

fn install_error(error: &PluginError) -> UpdateError {
    let declined = matches!(
        error,
        PluginError::Io(io)
            if matches!(io.raw_os_error(), Some(ERROR_ACCESS_DENIED | ERROR_CANCELLED))
    );
    if declined {
        return UpdateError::new(UpdateErrorKind::Cancelled, error.to_string());
    }
    plugin_error(error)
}

fn plugin_error(error: &PluginError) -> UpdateError {
    let kind = match error {
        PluginError::ReleaseNotFound
        | PluginError::TargetNotFound(_)
        | PluginError::TargetsNotFound(_) => UpdateErrorKind::NotPublished,
        PluginError::Reqwest(_) | PluginError::Network(_) => UpdateErrorKind::Network,
        PluginError::Minisign(_)
        | PluginError::Base64(_)
        | PluginError::SignatureUtf8(_)
        | PluginError::SignedVersionMismatch { .. }
        | PluginError::MissingSignedVersion => UpdateErrorKind::Signature,
        _ => UpdateErrorKind::Other,
    };
    UpdateError::new(kind, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_installer_can_be_loaded_for_every_attempt() {
        let file = store_installer(b"setup").expect("store the installer");
        for _ in 0..2 {
            assert_eq!(load_installer(&file).expect("load it"), b"setup");
        }
    }

    #[test]
    fn a_declined_uac_prompt_is_a_cancellation() {
        for code in [ERROR_ACCESS_DENIED, ERROR_CANCELLED] {
            let error = PluginError::Io(std::io::Error::from_raw_os_error(code));
            assert_eq!(install_error(&error).kind, UpdateErrorKind::Cancelled);
        }
        let disk_full = PluginError::Io(std::io::Error::from_raw_os_error(112));
        assert_eq!(install_error(&disk_full).kind, UpdateErrorKind::Other);
    }

    #[test]
    fn plugin_errors_map_to_what_the_user_can_act_on() {
        let kind = |error| plugin_error(&error).kind;
        assert_eq!(
            kind(PluginError::ReleaseNotFound),
            UpdateErrorKind::NotPublished
        );
        assert_eq!(
            kind(PluginError::Network("offline".to_owned())),
            UpdateErrorKind::Network
        );
        assert_eq!(
            kind(PluginError::MissingSignedVersion),
            UpdateErrorKind::Signature
        );
    }
}
