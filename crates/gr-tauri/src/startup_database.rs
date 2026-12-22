//! Opens the app database and loads the settings startup needs.

use std::path::PathBuf;

use gr_core::{AllSettings, ShortcutsSettings};
use gr_db::{Database, DbError};

use crate::startup_runtime;

/// The opened database and the settings every later setup step reads.
pub(crate) struct StartupDatabase {
    pub(crate) db: Database,
    pub(crate) settings: AllSettings,
}

/// Opens the database at `db_path`, migrates it and loads all settings, as a
/// single task on a runtime worker.
///
/// Every database call of startup belongs in this one task: the setup hook
/// runs on the main thread, whose 1 MiB stack is no place to run blocking
/// database work. Unreadable settings fall back to defaults; only a database
/// that cannot be opened fails startup.
pub(crate) fn open(db_path: PathBuf) -> Result<StartupDatabase, String> {
    let opened = startup_runtime::block_on_worker(open_and_load(db_path)).map_err(|e| {
        tracing::error!(error = %e, "database startup task failed");
        format!("database startup task failed: {e}")
    })?;
    opened.map_err(|e| {
        tracing::error!(error = %e, "failed to open database");
        format!("failed to open database: {e}")
    })
}

async fn open_and_load(db_path: PathBuf) -> Result<StartupDatabase, DbError> {
    let db = Database::open(&db_path).await?;
    db.migrate().await?;
    let mut settings = match db.settings().load_all().await {
        Ok(settings) => settings,
        Err(error) => {
            tracing::warn!(%error, "could not load settings; using defaults");
            AllSettings::default()
        }
    };
    persist_shortcut_defaults(&db, &mut settings.shortcuts).await;
    Ok(StartupDatabase { db, settings })
}

/// Backfills shortcut actions added since the bindings were saved and heals
/// stale default accelerators, persisting the result when anything changed.
async fn persist_shortcut_defaults(db: &Database, shortcuts: &mut ShortcutsSettings) {
    let binding_count = shortcuts.bindings.len();
    shortcuts.ensure_all_actions();
    let backfilled = shortcuts.bindings.len() != binding_count;
    let healed = shortcuts.heal_stale_defaults();
    if !(backfilled || healed) {
        return;
    }
    match db.settings().update_shortcuts(shortcuts.clone()).await {
        Ok(saved) => *shortcuts = saved,
        Err(error) => tracing::warn!(%error, "could not persist shortcut defaults"),
    }
}
