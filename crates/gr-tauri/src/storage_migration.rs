//! One-time move of a Store install's data out of the redirected `AppData` folder.
//!
//! Store builds before [`crate::app_storage`] kept the settings database and the default
//! voice-pack library under Tauri's `app_data_dir`, which MSIX silently redirects into the
//! package's `LocalCache\Roaming`. They now live in the package's `LocalState`; this moves an
//! existing user's data there so nothing is lost. Both folders sit in the same package
//! directory, so the move is normally a single `rename`. It runs before logging and the
//! database start, so it reports what it did instead of logging as it goes.
//!
//! An entry that fails to move stays in use where it is for that run (see
//! [`AppStorage::keep_legacy`]). Nothing is then created at its new location, so the next
//! start retries instead of finding a fresh, empty destination and skipping it for good.

use std::path::{Path, PathBuf};

use crate::app_storage::{AppStorage, InstallKind, LegacyEntry};
use crate::dir_move;

/// What [`migrate_legacy_store_data`] did, logged once logging is up.
#[derive(Debug, Default)]
#[must_use]
pub struct MigrationReport {
    moved: Vec<PathBuf>,
    /// Copied and in use at the new location, but the old copy could not be removed.
    leftovers: Vec<String>,
    /// Not moved; used at the legacy location this run and retried on the next start.
    failed: Vec<String>,
}

impl MigrationReport {
    pub fn log(&self) {
        for path in &self.moved {
            tracing::info!(path = %path.display(), "moved Store data out of redirected AppData");
        }
        for warning in &self.leftovers {
            tracing::warn!(%warning, "moved Store data but left the old copy behind");
        }
        for error in &self.failed {
            tracing::error!(
                %error,
                "could not move Store data out of redirected AppData; using it in place \
                 for now and retrying on the next start"
            );
        }
    }
}

/// How one entry's move ended.
#[derive(Debug, PartialEq, Eq)]
enum Moved {
    Completely,
    /// The data is complete at the destination; removing the source failed.
    LeavingSource(String),
}

/// Moves each legacy entry to the new root unless there is nothing to move or the new root
/// already has it, and points `storage` back at the legacy location for every entry that
/// failed. A no-op for a classic install and on every start after a successful one.
pub fn migrate_legacy_store_data(storage: &mut AppStorage) -> MigrationReport {
    let InstallKind::StorePackage { legacy_root } = storage.kind() else {
        return MigrationReport::default();
    };
    let legacy_root = legacy_root.clone();
    let (report, failed) = migrate(&legacy_root, storage.root());
    for entry in failed {
        storage.keep_legacy(entry);
    }
    report
}

fn migrate(legacy_root: &Path, new_root: &Path) -> (MigrationReport, Vec<LegacyEntry>) {
    let mut report = MigrationReport::default();
    let mut failed = Vec::new();
    if legacy_root == new_root {
        return (report, failed);
    }
    for entry in LegacyEntry::ALL {
        let src = legacy_root.join(entry.dir_name());
        let dst = new_root.join(entry.dir_name());
        if !src.is_dir() || dst.exists() {
            continue;
        }
        match move_entry(&src, &dst) {
            Ok(Moved::Completely) => report.moved.push(dst),
            Ok(Moved::LeavingSource(warning)) => {
                report.moved.push(dst);
                report.leftovers.push(warning);
            }
            Err(error) => {
                report.failed.push(format!("{}: {error}", src.display()));
                failed.push(entry);
            }
        }
    }
    (report, failed)
}

/// Moves `src` to `dst`: one `rename` when it can, otherwise a copy through a staging name,
/// so an interrupted copy never leaves a half-filled `dst` that a later start would mistake
/// for finished. The source is removed only once the complete copy sits at `dst`, and a
/// failure to remove it never touches that copy.
fn move_entry(src: &Path, dst: &Path) -> Result<Moved, String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(Moved::Completely);
    }

    let mut staging = dst.as_os_str().to_owned();
    staging.push(".migrating");
    let staging = PathBuf::from(staging);
    if staging.exists() {
        std::fs::remove_dir_all(&staging)
            .map_err(|e| format!("failed to clear {}: {e}", staging.display()))?;
    }
    // Only the copy needs the size (for its free-space check), so only it walks the tree.
    let (total_bytes, _) = dir_move::dir_stats(src);
    if let Err(error) = dir_move::copy_dir(src, &staging, total_bytes, &|_, _| {}) {
        // `src` is untouched by a copy, so dropping the partial staging copy loses nothing.
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    std::fs::rename(&staging, dst)
        .map_err(|e| format!("failed to finish {}: {e}", dst.display()))?;

    match std::fs::remove_dir_all(src) {
        Ok(()) => Ok(Moved::Completely),
        Err(error) => Ok(Moved::LeavingSource(format!(
            "{}: failed to remove the old copy: {error}",
            src.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn moves_database_and_library_to_the_new_root() {
        let legacy = tempfile::tempdir().unwrap();
        let new_root = tempfile::tempdir().unwrap();
        write(&legacy.path().join("gamereader/db/data"), "db");
        write(&legacy.path().join("library/pack/voice.zip"), "pack");

        let (report, failed) = migrate(legacy.path(), new_root.path());

        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(failed.is_empty());
        assert_eq!(report.moved.len(), 2);
        assert_eq!(
            fs::read_to_string(new_root.path().join("gamereader/db/data")).unwrap(),
            "db"
        );
        assert_eq!(
            fs::read_to_string(new_root.path().join("library/pack/voice.zip")).unwrap(),
            "pack"
        );
        assert!(!legacy.path().join("library").exists());
    }

    #[test]
    fn never_overwrites_data_already_in_the_new_root() {
        let legacy = tempfile::tempdir().unwrap();
        let new_root = tempfile::tempdir().unwrap();
        write(&legacy.path().join("gamereader/db/data"), "old");
        write(&new_root.path().join("gamereader/db/data"), "current");

        let (report, _) = migrate(legacy.path(), new_root.path());

        assert!(report.moved.is_empty());
        assert_eq!(
            fs::read_to_string(new_root.path().join("gamereader/db/data")).unwrap(),
            "current"
        );
        assert!(
            legacy.path().join("gamereader").exists(),
            "skipped data is left untouched"
        );
    }

    #[test]
    fn leaves_unrelated_legacy_entries_in_place() {
        let legacy = tempfile::tempdir().unwrap();
        let new_root = tempfile::tempdir().unwrap();
        write(&legacy.path().join("EBWebView/state"), "webview");

        let (report, _) = migrate(legacy.path(), new_root.path());

        assert!(report.moved.is_empty());
        assert!(legacy.path().join("EBWebView/state").exists());
        assert!(!new_root.path().join("EBWebView").exists());
    }

    #[test]
    fn classic_install_is_never_migrated() {
        let mut storage = AppStorage::classic(PathBuf::from("data"), PathBuf::from("logs"));

        let report = migrate_legacy_store_data(&mut storage);

        assert!(report.moved.is_empty() && report.failed.is_empty());
    }

    #[test]
    fn a_stale_staging_folder_from_an_interrupted_run_is_replaced() {
        let legacy = tempfile::tempdir().unwrap();
        let new_root = tempfile::tempdir().unwrap();
        write(&legacy.path().join("library/pack/voice.zip"), "pack");
        write(&new_root.path().join("library.migrating/partial"), "half");

        let (report, _) = migrate(legacy.path(), new_root.path());

        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(new_root.path().join("library/pack/voice.zip").exists());
        assert!(!new_root.path().join("library/partial").exists());
    }

    #[test]
    fn a_failed_entry_stays_in_use_at_the_legacy_location() {
        let legacy = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        write(&legacy.path().join("gamereader/db/data"), "db");
        // A file where the new root's directory should be makes every move into it fail.
        let new_root = parent.path().join("LocalState");
        fs::write(&new_root, "not a directory").unwrap();
        let mut storage = AppStorage::store_package(new_root, legacy.path().to_path_buf());

        let report = migrate_legacy_store_data(&mut storage);

        assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
        assert_eq!(storage.data_dir(), legacy.path().join("gamereader"));
        assert_eq!(
            fs::read_to_string(legacy.path().join("gamereader/db/data")).unwrap(),
            "db",
            "the legacy data survives a failed move untouched"
        );
    }
}
