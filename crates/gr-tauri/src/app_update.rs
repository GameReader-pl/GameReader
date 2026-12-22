//! Composition of the app self-update flow: picks the update source of this
//! installation, connects it to the rest of the app and the frontend, and checks for
//! updates on a schedule. The flow itself lives in `gr-update`.

mod channel;
mod install_gate;
#[cfg(windows)]
mod installer_source;
#[cfg(windows)]
mod prompt_window;
mod schedule;
mod status_events;

use std::sync::Arc;

use gr_update::{AppUpdater, AppUpdaterDeps};
use tauri::{AppHandle, Manager};

pub use status_events::AppUpdateStatusChanged;

use channel::UpdateDelivery;
use install_gate::AppInstallGate;
use status_events::UpdateStatusEvents;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Manages the [`AppUpdater`] of this installation and starts its schedule.
///
/// Never fails startup: an installation without a usable update source gets an
/// updater that reports why.
pub(crate) fn init(app: &AppHandle) {
    let updater = match channel::resolve(app) {
        Ok(UpdateDelivery { channel, source }) => {
            tracing::info!(?channel, "app updates available");
            AppUpdater::new(AppUpdaterDeps {
                channel,
                current_version: APP_VERSION.to_owned(),
                source,
                gate: Arc::new(AppInstallGate::new(app.clone())),
                sink: Arc::new(UpdateStatusEvents::new(app.clone())),
            })
        }
        Err(reason) => {
            tracing::info!(%reason, "app updates unavailable for this installation");
            AppUpdater::unsupported(reason, APP_VERSION)
        }
    };
    let supported = updater.is_supported();
    app.manage(updater);
    if supported {
        tauri::async_runtime::spawn(schedule::run(app.clone()));
    }
}
