use std::sync::Arc;

use gr_core::{UpdateChannel, UpdateSource};
use tauri::utils::config::BundleType;
use tauri::AppHandle;

use crate::app_storage::{AppStorage, InstallKind};

/// How this installation receives updates.
pub(super) struct UpdateDelivery {
    pub(super) channel: UpdateChannel,
    pub(super) source: Arc<dyn UpdateSource>,
}

/// Creates the update source of the running installation, or says why it has
/// none. A new channel needs an arm in [`select`] and one here.
pub(super) fn resolve(app: &AppHandle) -> Result<UpdateDelivery, String> {
    use tauri::Manager;

    let storage = app.state::<AppStorage>();
    let channel = select(storage.kind(), tauri::utils::platform::bundle_type());
    let source = match &channel {
        UpdateChannel::Installer => installer_source(app)?,
        UpdateChannel::Store => store_source(app)?,
        UpdateChannel::Unsupported { reason } => return Err(reason.clone()),
    };
    Ok(UpdateDelivery { channel, source })
}

/// Picks the channel from how the app was installed. The Store package is built
/// from the MSI, so the package identity decides before the bundle type.
fn select(install: &InstallKind, bundle: Option<BundleType>) -> UpdateChannel {
    let reason = match (install, bundle) {
        (InstallKind::StorePackage { .. }, _) => return UpdateChannel::Store,
        (InstallKind::Classic, Some(BundleType::Nsis)) => return UpdateChannel::Installer,
        (InstallKind::Classic, Some(BundleType::Msi)) => {
            "an MSI installation is updated by whoever deployed it"
        }
        (InstallKind::Classic, _) => "this build was not installed from a release package",
    };
    UpdateChannel::Unsupported {
        reason: reason.to_owned(),
    }
}

#[cfg(windows)]
fn installer_source(app: &AppHandle) -> Result<Arc<dyn UpdateSource>, String> {
    use super::installer_source::InstallerUpdateSource;

    InstallerUpdateSource::new(app.clone())
        .map(|source| Arc::new(source) as Arc<dyn UpdateSource>)
        .map_err(|error| format!("the updater could not be set up: {error}"))
}

#[cfg(windows)]
fn store_source(app: &AppHandle) -> Result<Arc<dyn UpdateSource>, String> {
    use super::prompt_window::MainPromptWindow;

    gr_os::store_update_source(Arc::new(MainPromptWindow::new(app.clone())))
        .ok_or_else(|| "the Microsoft Store is not available".to_owned())
}

#[cfg(not(windows))]
fn installer_source(_app: &AppHandle) -> Result<Arc<dyn UpdateSource>, String> {
    Err("the installer channel exists only on Windows".to_owned())
}

#[cfg(not(windows))]
fn store_source(_app: &AppHandle) -> Result<Arc<dyn UpdateSource>, String> {
    Err("the Microsoft Store exists only on Windows".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_package() -> InstallKind {
        InstallKind::StorePackage {
            legacy_root: "C:/legacy".into(),
        }
    }

    #[test]
    fn each_install_kind_gets_its_own_channel() {
        assert_eq!(
            select(&InstallKind::Classic, Some(BundleType::Nsis)),
            UpdateChannel::Installer
        );
        assert_eq!(
            select(&store_package(), Some(BundleType::Msi)),
            UpdateChannel::Store
        );
    }

    #[test]
    fn msi_and_development_builds_cannot_update_themselves() {
        for bundle in [Some(BundleType::Msi), None] {
            assert!(matches!(
                select(&InstallKind::Classic, bundle),
                UpdateChannel::Unsupported { .. }
            ));
        }
    }
}
