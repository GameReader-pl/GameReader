//! Detection and removal of the legacy SurrealKV store, without opening it.
//!
//! The shipped store owns exactly these entries:
//!
//! - `manifest/`, `sstables/`, `wal/`, `vlog/` — the SurrealKV data files;
//! - `MIGRATING` — SurrealKV's interrupted-conversion marker.
//!
//! `LOCK` is the engine's lock file and is deliberately preserved (it is
//! opened, locked and never truncated; the old engine writes a PID into it
//! only after acquiring the lock). Backups (`surrealdb3-backup`,
//! `_surrealkv_v0_backup`, `_rocksdb_backup`), `MIGRATING_ROCKSDB`, session
//! logs, duck journals, hook runtime files, pack archives and every other
//! name are outside the allowlist and are never touched.
//!
//! Removal never recurses through a symlink or a Windows reparse point. Every
//! path is re-checked with `symlink_metadata` during preflight and again while
//! walking, and the tree is removed entry-by-entry rather than through
//! `remove_dir_all`.

use std::collections::BTreeSet;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

use fs4::FileExt;

use crate::error::DbError;

/// One verified legacy-store entry. The variants are also the only names that
/// a durable reset journal may contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LegacyEntry {
    Manifest,
    Sstables,
    Wal,
    Vlog,
    Migrating,
}

impl LegacyEntry {
    pub(crate) const ALL: [Self; 5] = [
        Self::Manifest,
        Self::Sstables,
        Self::Wal,
        Self::Vlog,
        Self::Migrating,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::Sstables => "sstables",
            Self::Wal => "wal",
            Self::Vlog => "vlog",
            Self::Migrating => "MIGRATING",
        }
    }

    pub(crate) const fn is_directory(self) -> bool {
        !matches!(self, Self::Migrating)
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|entry| entry.name() == name)
    }
}

/// An exclusive lock on the legacy engine's own `LOCK` file.
///
/// Acquiring it before detection/removal makes a running old GameReader fail
/// its open or makes us fail with [`DbError::LegacyStoreBusy`]. We do not
/// claim that a new-app-owned lock file excludes old processes; this is the
/// actual file and OS primitive the shipped SurrealKV engines use.
#[derive(Debug)]
pub(crate) struct LegacyStoreLock {
    file: File,
}

impl LegacyStoreLock {
    pub(crate) fn acquire(directory: &Path) -> Result<Self, DbError> {
        let path = directory.join("LOCK");
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if is_reparse_point(&metadata) {
                    return Err(unsafe_entry(
                        &path,
                        "LOCK is a symlink/reparse point; refusing to follow it",
                    ));
                }
                if !metadata.is_file() {
                    return Err(unsafe_entry(&path, "LOCK is not a regular file"));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&path, error)),
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|source| io_error(&path, source))?;
        match FileExt::try_lock(&file) {
            Ok(()) => Ok(Self { file }),
            Err(fs4::TryLockError::WouldBlock) => {
                tracing::warn!(path = %path.display(), "legacy store lock is held; refusing reset");
                Err(DbError::LegacyStoreBusy { path })
            }
            Err(fs4::TryLockError::Error(source)) => Err(io_error(&path, source)),
        }
    }
}

impl Drop for LegacyStoreLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

/// Detects the verified store entries that currently exist.
///
/// A symlink/reparse point or a name with the wrong type is a hard error, not
/// something to skip: silently leaving half a store behind would make a
/// later open look like a successful reset.
pub(crate) fn detect(directory: &Path) -> Result<Vec<LegacyEntry>, DbError> {
    let mut found = Vec::new();
    for entry in LegacyEntry::ALL {
        let path = directory.join(entry.name());
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                check_entry_type(entry, &path, &metadata)?;
                found.push(entry);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&path, error)),
        }
    }
    Ok(found)
}

/// Non-failing detection for a completed SQLite database. Legacy remnants are
/// only reported; an initialized database is never reset because they appear.
pub(crate) fn detect_for_warning(directory: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in LegacyEntry::ALL {
        let path = directory.join(entry.name());
        if fs::symlink_metadata(&path).is_ok() {
            found.push(entry.name().to_owned());
        }
    }
    found
}

/// Combines the durable journal with a fresh detection.
///
/// The journal is authoritative for names that disappeared; freshly detected
/// entries are added so a crash followed by a new old-app write is still
/// cleaned up before the SQLite database is marked initialized.
pub(crate) fn merge_targets(
    recorded: &[String],
    detected: &[LegacyEntry],
) -> Result<Vec<LegacyEntry>, DbError> {
    let mut targets = BTreeSet::new();
    for name in recorded {
        let entry = LegacyEntry::from_name(name).ok_or_else(|| {
            DbError::InvalidState(format!("reset journal contains unknown target {name:?}"))
        })?;
        targets.insert(entry);
    }
    targets.extend(detected.iter().copied());
    Ok(targets.into_iter().collect())
}

pub(crate) fn names(entries: &[LegacyEntry]) -> Vec<&'static str> {
    entries.iter().map(|entry| entry.name()).collect()
}

/// Checks every target before the first removal. This is what guarantees a
/// symlinked `manifest/` cannot make us delete an unrelated directory: the
/// error is returned while the whole store is still intact.
pub(crate) fn preflight(directory: &Path, entries: &[LegacyEntry]) -> Result<(), DbError> {
    for entry in entries {
        let path = directory.join(entry.name());
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                check_entry_type(*entry, &path, &metadata)?;
                if entry.is_directory() {
                    scan_tree(&path)?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&path, error)),
        }
    }
    Ok(())
}

/// Removes the allowlisted entries. Missing entries are success (a previous
/// attempt or the user already removed them), which makes the operation
/// idempotent. Any unsafe entry aborts the whole reset before a byte is
/// removed.
#[cfg(test)]
pub(crate) fn remove_entries(directory: &Path, entries: &[LegacyEntry]) -> Result<(), DbError> {
    preflight(directory, entries)?;
    for entry in entries {
        remove_one(directory, *entry)?;
    }
    Ok(())
}

/// Removes one already-preflighted entry. Missing is success, which makes a
/// resumed reset idempotent.
pub(crate) fn remove_one(directory: &Path, entry: LegacyEntry) -> Result<(), DbError> {
    let path = directory.join(entry.name());
    match fs::symlink_metadata(&path) {
        Ok(_) => remove_path(&path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(&path, error)),
    }
}

fn scan_tree(path: &Path) -> Result<(), DbError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if is_reparse_point(&metadata) {
        return Err(unsafe_entry(
            path,
            "symlink/reparse point inside a legacy store",
        ));
    }
    if metadata.is_dir() {
        for child in fs::read_dir(path).map_err(|error| io_error(path, error))? {
            let child = child.map_err(|error| io_error(path, error))?;
            scan_tree(&child.path())?;
        }
        Ok(())
    } else if metadata.is_file() {
        Ok(())
    } else {
        Err(unsafe_entry(path, "not a regular file or directory"))
    }
}

fn remove_path(path: &Path) -> Result<(), DbError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if is_reparse_point(&metadata) {
        return Err(unsafe_entry(
            path,
            "symlink/reparse point inside a legacy store",
        ));
    }
    if metadata.is_dir() {
        for child in fs::read_dir(path).map_err(|error| io_error(path, error))? {
            let child = child.map_err(|error| io_error(path, error))?;
            remove_path(&child.path())?;
        }
        fs::remove_dir(path).map_err(|error| io_error(path, error))
    } else if metadata.is_file() {
        fs::remove_file(path).map_err(|error| io_error(path, error))
    } else {
        Err(unsafe_entry(path, "not a regular file or directory"))
    }
}

fn check_entry_type(entry: LegacyEntry, path: &Path, metadata: &Metadata) -> Result<(), DbError> {
    if is_reparse_point(metadata) {
        return Err(unsafe_entry(path, "symlink/reparse point"));
    }
    let correct = if entry.is_directory() {
        metadata.is_dir()
    } else {
        metadata.is_file()
    };
    if !correct {
        return Err(unsafe_entry(
            path,
            if entry.is_directory() {
                "expected a directory for a legacy store entry"
            } else {
                "expected a regular file for a legacy store marker"
            },
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn is_reparse_point(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_point(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn unsafe_entry(path: &Path, reason: &str) -> DbError {
    DbError::UnsafeLegacyEntry {
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    }
}

fn io_error(path: &Path, source: io::Error) -> DbError {
    DbError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn dirs() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    #[test]
    fn detects_only_allowlisted_entries() {
        let root = dirs();
        fs::create_dir(root.path().join("manifest")).unwrap();
        fs::create_dir(root.path().join("sessions")).unwrap();
        fs::write(root.path().join("MIGRATING"), b"marker").unwrap();
        fs::write(root.path().join("notes.txt"), b"keep").unwrap();

        let found = detect(root.path()).expect("detect");
        assert_eq!(found, vec![LegacyEntry::Manifest, LegacyEntry::Migrating]);
    }

    #[test]
    fn missing_store_is_empty_not_an_error() {
        let root = dirs();
        assert!(detect(root.path()).expect("detect").is_empty());
    }

    #[test]
    fn removal_leaves_unrelated_files_and_lock_bytes() {
        let root = dirs();
        fs::create_dir_all(root.path().join("manifest/0001")).unwrap();
        fs::write(root.path().join("manifest/0001/CURRENT"), b"data").unwrap();
        fs::create_dir(root.path().join("wal")).unwrap();
        fs::write(root.path().join("wal/0001.wal"), b"wal").unwrap();
        fs::write(root.path().join("MIGRATING"), b"marker").unwrap();
        fs::write(root.path().join("LOCK"), b"pid").unwrap();
        fs::create_dir(root.path().join("sessions")).unwrap();
        fs::write(root.path().join("sessions/session.jsonl"), b"session").unwrap();

        let entries = detect(root.path()).expect("detect");
        remove_entries(root.path(), &entries).expect("remove");

        assert!(!root.path().join("manifest").exists());
        assert!(!root.path().join("wal").exists());
        assert!(!root.path().join("MIGRATING").exists());
        assert_eq!(fs::read(root.path().join("LOCK")).unwrap(), b"pid");
        assert_eq!(
            fs::read(root.path().join("sessions/session.jsonl")).unwrap(),
            b"session"
        );
    }

    #[test]
    fn wrong_entry_type_is_refused_without_deleting() {
        let root = dirs();
        fs::write(root.path().join("manifest"), b"not a directory").unwrap();

        let error = detect(root.path()).expect_err("wrong type");
        assert!(matches!(error, DbError::UnsafeLegacyEntry { .. }));
        assert!(root.path().join("manifest").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_entry_is_refused_and_target_survives() {
        let root = dirs();
        let outside = dirs();
        let sentinel = outside.path().join("sentinel");
        fs::write(&sentinel, b"keep").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("manifest")).unwrap();

        let error = detect(root.path()).expect_err("symlink");
        assert!(matches!(error, DbError::UnsafeLegacyEntry { .. }));
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn nested_symlink_is_refused_before_any_removal() {
        let root = dirs();
        let outside = dirs();
        let sentinel = outside.path().join("sentinel");
        fs::write(&sentinel, b"keep").unwrap();
        fs::create_dir(root.path().join("manifest")).unwrap();
        fs::write(root.path().join("manifest/keep"), b"store").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("manifest/link")).unwrap();

        let entries = detect(root.path()).expect("detect");
        let error = remove_entries(root.path(), &entries).expect_err("nested symlink");
        assert!(matches!(error, DbError::UnsafeLegacyEntry { .. }));
        assert!(root.path().join("manifest/keep").exists());
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }

    #[test]
    fn lock_refuses_a_competing_holder() {
        let root = dirs();
        let path = root.path().join("LOCK");
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap();
        file.write_all(b"pid").unwrap();
        FileExt::lock(&file).unwrap();

        let error = LegacyStoreLock::acquire(root.path()).expect_err("busy");
        assert!(matches!(error, DbError::LegacyStoreBusy { .. }));
    }
}
