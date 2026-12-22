use std::time::Duration;

use gr_db::Database;
use gr_update::{AppUpdater, CheckTrigger};
use tauri::{AppHandle, Manager};

/// Keeps the first check out of the way of the rest of startup.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Checks for updates shortly after startup and then every hour.
///
/// The setting is read before each check, so a change applies without a restart.
pub(super) async fn run(app: AppHandle) {
    let updater = app.state::<AppUpdater>();
    let db = app.state::<Database>();
    tokio::time::sleep(FIRST_CHECK_DELAY).await;
    loop {
        match db.settings().load_all().await {
            Ok(all) if all.system.check_updates_automatically => {
                updater.check(CheckTrigger::Automatic).await;
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "skipped an update check: settings are unreadable");
            }
        }
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}
