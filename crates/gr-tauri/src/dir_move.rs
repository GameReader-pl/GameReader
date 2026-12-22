//! Blocking whole-directory moves with a copy fallback, shared by the user-driven library
//! relocation (`commands::library_path`) and the one-time Store data migration
//! (`crate::storage_migration`).
//!
//! Progress goes through a `(copied_bytes, total_bytes)` callback instead of an
//! `AppHandle`, so the moves can be tested without a running Tauri app.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Extra headroom required at the destination beyond the measured data size,
/// since the measurement can go slightly stale between the preview and the
/// actual move (new packs imported in between, filesystem overhead, etc).
const SPACE_SAFETY_MARGIN_PERCENT: u64 = 5;

/// Total size and file count of everything under `dir`. Missing `dir` (nothing
/// has been imported yet) reads as an empty tree, not an error.
pub fn dir_stats(dir: &Path) -> (u64, u64) {
    let mut total_bytes = 0u64;
    let mut total_files = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                total_files += 1;
                total_bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    (total_bytes, total_files)
}

/// `data_size_bytes` plus the safety margin, saturating.
pub fn required_with_margin(data_size_bytes: u64) -> u64 {
    data_size_bytes
        .saturating_add(data_size_bytes.saturating_mul(SPACE_SAFETY_MARGIN_PERCENT) / 100)
}

/// Free space on the volume backing `dir`. An unreadable volume reads as
/// unbounded so a probe failure never blocks a move on its own — the copy
/// itself will surface the real error.
pub fn free_space_of(dir: &Path) -> u64 {
    fs4::free_space(dir).unwrap_or(u64::MAX)
}

/// Moves `src` to `dst`. Tries a same-volume `rename` first (instant, atomic);
/// on any failure — most commonly a cross-device move, or a destination that
/// already exists — falls back to [`copy_dir`] followed by removing `src`. The
/// source is only ever deleted after every byte has been copied successfully,
/// so a failure mid-copy leaves the original data intact.
pub fn move_dir(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    create_parent(dst)?;
    if !dst.exists() && std::fs::rename(src, dst).is_ok() {
        on_progress(total_bytes, total_bytes);
        return Ok(());
    }
    copy_dir(src, dst, total_bytes, on_progress)?;
    std::fs::remove_dir_all(src).map_err(|e| {
        format!(
            "copied data to the new location but failed to remove the old copy at {}: {e}",
            src.display()
        )
    })
}

/// Recursively copies `src` into `dst` (created as needed), after checking that
/// the destination volume can hold `total_bytes` plus the safety margin. Leaves
/// `src` untouched.
pub fn copy_dir(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    let parent = create_parent(dst)?;
    // Only a copy consumes space at the destination, so this is where the
    // free-space gate belongs. Checking it before a `rename` would refuse
    // same-volume moves that need no space whatsoever.
    let required = required_with_margin(total_bytes);
    let available = free_space_of(parent);
    if available < required {
        return Err(format!(
            "not enough disk space at destination: need about {required} bytes, only {available} available"
        ));
    }
    let copied = AtomicU64::new(0);
    copy_dir_recursive(src, dst, total_bytes, &copied, on_progress)
}

fn create_parent(dst: &Path) -> Result<&Path, String> {
    let parent = dst
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", dst.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    Ok(parent)
}

fn copy_dir_recursive(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    copied: &AtomicU64,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("failed to create {}: {e}", dst.display()))?;
    let entries =
        std::fs::read_dir(src).map_err(|e| format!("failed to read {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path, total_bytes, copied, on_progress)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)
                .map_err(|e| format!("failed to copy {}: {e}", src_path.display()))?;
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let copied_bytes = copied.fetch_add(size, Ordering::Relaxed) + size;
            on_progress(copied_bytes, total_bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn touch(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn required_with_margin_adds_five_percent_and_saturates() {
        assert_eq!(required_with_margin(100), 105);
        assert_eq!(required_with_margin(0), 0);
        assert_eq!(required_with_margin(u64::MAX), u64::MAX);
    }

    #[test]
    fn free_space_of_returns_a_bounded_value_for_a_real_dir() {
        let root = tempfile::tempdir().unwrap();
        // Just needs to not be the u64::MAX fallback for a real, accessible dir.
        assert!(free_space_of(root.path()) < u64::MAX);
    }

    #[test]
    fn dir_stats_counts_files_recursively() {
        let root = tempfile::tempdir().unwrap();
        touch(root.path(), "a.txt", b"hello");
        let nested = root.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        touch(&nested, "b.txt", b"world!");

        let (bytes, files) = dir_stats(root.path());
        assert_eq!(files, 2);
        assert_eq!(bytes, 5 + 6);
    }

    #[test]
    fn dir_stats_missing_dir_reads_as_empty() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("nope");
        assert_eq!(dir_stats(&missing), (0, 0));
    }

    #[test]
    fn move_dir_uses_fast_rename_when_destination_absent() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        touch(&src, "a.txt", b"hi");
        let dst = root.path().join("dst");

        let events: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
        let on_progress = |copied, total| events.lock().unwrap().push((copied, total));
        move_dir(&src, &dst, 2, &on_progress).expect("rename should succeed");

        assert!(!src.exists(), "rename removes the source implicitly");
        assert!(dst.join("a.txt").is_file());
        assert_eq!(
            *events.lock().unwrap(),
            vec![(2, 2)],
            "fast path reports one 100% tick"
        );
    }

    #[test]
    fn move_dir_falls_back_to_copy_when_destination_already_exists() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        touch(&src, "a.txt", b"hello");
        let nested = src.join("nested");
        std::fs::create_dir(&nested).unwrap();
        touch(&nested, "b.txt", b"world!");

        // Pre-creating the destination defeats the `!dst.exists()` fast-path
        // gate deterministically (no real cross-device volume needed in CI),
        // forcing the recursive-copy fallback.
        let dst = root.path().join("dst");
        std::fs::create_dir(&dst).unwrap();

        let events: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
        let on_progress = |copied, total| events.lock().unwrap().push((copied, total));
        let (total_bytes, _) = dir_stats(&src);
        move_dir(&src, &dst, total_bytes, &on_progress).expect("copy fallback should succeed");

        assert!(!src.exists(), "source removed only after full copy");
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"hello");
        assert_eq!(
            std::fs::read(dst.join("nested").join("b.txt")).unwrap(),
            b"world!"
        );
        assert_eq!(
            events.lock().unwrap().len(),
            2,
            "one progress tick per copied file"
        );
    }

    #[test]
    fn move_dir_rejects_when_not_enough_disk_space() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        touch(&src, "a.txt", b"hello");
        // Destination pre-exists so the copy (space-checked) path is forced.
        let dst = root.path().join("dst");
        std::fs::create_dir(&dst).unwrap();

        // No real disk has u64::MAX bytes free, so this deterministically
        // exercises the "not enough space" branch without mocking `fs4`.
        let result = move_dir(&src, &dst, u64::MAX, &|_, _| {});
        let err = result.expect_err("must refuse an impossible size requirement");
        assert!(err.contains("not enough disk space"), "got: {err}");
        assert!(src.exists(), "source must survive a refused move");
    }

    #[test]
    fn copy_dir_leaves_the_source_in_place() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        touch(&src, "a.txt", b"hello");
        let dst = root.path().join("dst");

        copy_dir(&src, &dst, 5, &|_, _| {}).unwrap();

        assert!(src.join("a.txt").is_file());
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"hello");
    }
}
