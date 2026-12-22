//! Path-walking utilities. Pure file-system reads; no zip knowledge.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// One regular file inside a pack subfolder, carrying everything the
/// builder needs about it: the byte length (progress total) and the mtime
/// (zip entry date).
///
/// Both fields come from the directory enumeration itself. On Windows
/// `DirEntry::metadata()` is served out of the `FindFirstFileW` record that
/// `read_dir` already produced — no `stat` syscall, no file open, no
/// Defender scan. Listing `audio/` once and carrying these values is what
/// keeps a 150k-clip build from paying five separate metadata syscalls per
/// clip (size total, file count, listing, mtime, progress tick).
pub(super) struct PackFile {
    pub path: PathBuf,
    pub len: u64,
    /// `None` when the mtime was unreadable; the zip entry then falls back
    /// to the zip crate's 1980-01-01 default.
    pub modified: Option<SystemTime>,
}

/// Returns the regular-file children of `dir`, sorted by full path.
/// Returns an empty `Vec` if the directory is missing or unreadable.
pub(super) fn list_files_sorted(dir: &Path) -> Vec<PackFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PackFile> = entries
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            Some(PackFile {
                path: entry.path(),
                len: metadata.len(),
                modified: metadata.modified().ok(),
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// Sum of the byte lengths of an already-enumerated listing.
pub(super) fn total_bytes(files: &[PackFile]) -> u64 {
    files.iter().map(|f| f.len).sum()
}

/// Returns the byte length of `path`, or `None` if it cannot be stat'd.
/// Only used for the handful of single-file pack entries — directory
/// contents carry their length on [`PackFile`] instead.
pub(super) fn file_size(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}
