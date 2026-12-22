use gr_core::AppUpdateStatus;
use gr_update::{AppUpdater, CheckTrigger};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Microsoft Store page that lists pending updates.
const STORE_UPDATES_URI: &str = "ms-windows-store://downloadsandupdates";

/// Returns the current app update status.
#[tauri::command]
#[specta::specta]
pub fn get_app_update_status(updater: State<'_, AppUpdater>) -> AppUpdateStatus {
    updater.status()
}

/// Looks for a newer app version. The result arrives as
/// `app-update-status-changed`, like that of every operation below.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub async fn check_for_app_update(app: AppHandle) {
    app.state::<AppUpdater>().check(CheckTrigger::Manual).await;
}

/// Downloads the available update.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub async fn download_app_update(app: AppHandle) {
    app.state::<AppUpdater>().download().await;
}

/// Installs the downloaded update, which closes the app. Refused during a
/// session.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub async fn install_app_update(app: AppHandle) {
    app.state::<AppUpdater>().install().await;
}

/// Opens the Microsoft Store's update list, for when the Store does not update
/// the app from here.
///
/// # Errors
///
/// Returns why the Store could not be opened.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app))]
pub fn open_store_updates(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(STORE_UPDATES_URI, None::<&str>)
        .map_err(|error| error.to_string())
}
