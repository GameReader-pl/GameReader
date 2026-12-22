use async_trait::async_trait;
use gr_core::{InstallGate, InstallPermit, UpdateError, UpdateErrorKind};
use tauri::{AppHandle, Manager};

use crate::pack_work::PackWork;
use crate::portal_lifecycle::PortalSessionLifecycle;
use crate::session_events::SharedSession;

/// Refuses an installation during a game session or while pack files are being
/// changed.
///
/// The permit holds the session lifecycle transition and blocks [`PackWork`],
/// so neither can start while the installer is taking over.
pub(super) struct AppInstallGate {
    app: AppHandle,
}

impl AppInstallGate {
    pub(super) fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

#[async_trait]
impl InstallGate for AppInstallGate {
    async fn acquire(&self) -> Result<InstallPermit<'_>, UpdateError> {
        let lifecycle = self.app.state::<PortalSessionLifecycle>().inner();
        let transition = lifecycle.begin_transition().await;
        let session = self.app.state::<SharedSession>().inner();
        if transition.session_is_active() || session.lock().await.is_some() {
            return Err(UpdateError::new(
                UpdateErrorKind::SessionActive,
                "a game session is running",
            ));
        }
        let pack_work = self.app.state::<PackWork>().inner();
        let blocked = pack_work.try_block().ok_or_else(|| {
            UpdateError::new(UpdateErrorKind::PackWorkActive, "pack files are changing")
        })?;
        Ok(Box::new((transition, blocked)))
    }
}
