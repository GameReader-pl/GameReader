use std::path::PathBuf;

use gr_db::Database;
use tauri::AppHandle;

/// Resolves the voice-pack library root: the user-configured
/// `LibrarySettings::library_path` if one is set, otherwise the storage root
/// of this install (see [`crate::app_storage`]). This is distinct from the
/// settings database's own directory — `AppStorage::data_dir` — which never
/// moves.
pub async fn library_root(app: &AppHandle, db: &Database) -> Result<PathBuf, String> {
    let library = db
        .settings()
        .load_library()
        .await
        .map_err(|e| format!("failed to load settings: {e}"))?;
    resolve(app, library.library_path.as_deref())
}

/// Same resolution rule as [`library_root`], for callers that already have
/// the loaded `library_path` at hand (e.g. app setup, which loads settings
/// once up front).
pub fn resolve(app: &AppHandle, library_path: Option<&str>) -> Result<PathBuf, String> {
    match library_path {
        Some(path) => Ok(PathBuf::from(path)),
        None => default_library_root(app),
    }
}

/// The default library root when no override is set: the install's storage
/// root — the OS app-data directory for a classic install, the package's
/// `LocalState` for a Microsoft Store one (whose redirected `AppData` the
/// hooked game and Explorer cannot see). Exposed so the reset command can
/// compute the destination without loading settings.
pub fn default_library_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::app_storage::of(app)
        .default_library_root()
        .to_path_buf())
}
