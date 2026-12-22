use std::path::{Path, PathBuf};
use std::sync::Arc;

use gr_core::LibrarySettings;
use gr_db::Database;
use gr_library::ZipVoicePackLoader;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::dir_move;
use crate::error::command_error;
use crate::library_paths::library_root;
use crate::pack_work::PackWork;
use crate::settings_runtime::SessionActive;

/// Emitted while a library move's copy-fallback path is running so the UI can
/// render a progress bar. Not emitted for the common same-volume `rename`
/// case, which is effectively instant.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct LibraryMoveProgress {
    #[specta(type = f64)]
    pub copied_bytes: u64,
    #[specta(type = f64)]
    pub total_bytes: u64,
}

/// What a library-path change would do, computed before anything is touched
/// so the frontend can show a confirmation with real numbers and disable the
/// confirm button on any condition that would make `set_library_path` fail.
#[derive(Debug, Clone, Serialize, Type)]
pub struct LibraryMovePreview {
    pub current_path: String,
    pub new_path: String,
    /// `new_path` resolves to the same location as `current_path` — nothing to do.
    pub is_same_path: bool,
    #[specta(type = f64)]
    pub data_size_bytes: u64,
    #[specta(type = f64)]
    pub file_count: u64,
    #[specta(type = f64)]
    pub available_space_bytes: u64,
    pub has_enough_space: bool,
    /// `new_path` is nested inside the current library path or vice versa —
    /// `set_library_path` rejects this outright, so surface it up front.
    pub is_nested: bool,
    /// The destination's `library/` folder already has files in it (a previous
    /// move, or the user pointing back at an old location). Not blocking —
    /// same-named files would be overwritten with (presumably identical)
    /// content — but worth a visible warning before the user commits.
    pub destination_has_data: bool,
    /// A session is currently running, which blocks `set_library_path`.
    pub session_active: bool,
}

/// The library root actually in effect right now — the persisted override if
/// one is set, otherwise the resolved OS default. Used to populate the
/// settings page's path field on load, so it always shows a real, absolute
/// path rather than going blank (or showing a placeholder) until the user
/// picks something.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app))]
pub async fn get_library_path(
    state: State<'_, Database>,
    app: AppHandle,
) -> Result<String, String> {
    let root = library_root(&app, &state).await?;
    Ok(root.display().to_string())
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, session_active))]
pub async fn preview_library_move(
    state: State<'_, Database>,
    app: AppHandle,
    session_active: State<'_, SessionActive>,
    new_path: String,
) -> Result<LibraryMovePreview, String> {
    let current_root = library_root(&app, &state).await?;
    let new_root = normalize_new_path(&new_path)?;
    let is_same_path = paths_equal(&current_root, &new_root);

    let old_library_dir = current_root.join("library");
    let new_library_dir = new_root.join("library");
    let is_nested = !is_same_path && paths_nested(&old_library_dir, &new_library_dir);

    let (data_size_bytes, file_count) = tokio::task::spawn_blocking({
        let old_library_dir = old_library_dir.clone();
        move || dir_move::dir_stats(&old_library_dir)
    })
    .await
    .map_err(|e| format!("library size scan task panicked: {e}"))?;

    let destination_has_data = tokio::task::spawn_blocking({
        let new_library_dir = new_library_dir.clone();
        move || dir_has_entries(&new_library_dir)
    })
    .await
    .map_err(|e| format!("destination scan task panicked: {e}"))?;

    let available_space_bytes = if is_same_path {
        0
    } else {
        free_space_at(&new_root).await?
    };

    // A move within one volume is a `rename`: instant, and it consumes no space
    // at the destination at all. Gating that on free space would refuse to
    // relocate a 50 GB library into a sibling folder on a drive with 10 GB left.
    // The authoritative check lives in `dir_move::move_dir`, on the copy path only — this
    // one just keeps the dialog from blocking a move that would in fact succeed.
    let has_enough_space = is_same_path
        || same_volume(&current_root, &new_root)
        || available_space_bytes >= dir_move::required_with_margin(data_size_bytes);

    Ok(LibraryMovePreview {
        current_path: current_root.display().to_string(),
        new_path: new_root.display().to_string(),
        is_same_path,
        data_size_bytes,
        file_count,
        available_space_bytes,
        has_enough_space,
        is_nested,
        destination_has_data,
        session_active: session_active.is_active(),
    })
}

/// Resets the library path override back to the default location (see
/// `crate::app_storage::AppStorage::root`).
/// If data exists at the previous custom location, it is moved to the default
/// location so the user doesn't end up with a split library.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, session_active, pack_work))]
pub async fn reset_library_path(
    state: State<'_, Database>,
    app: AppHandle,
    session_active: State<'_, SessionActive>,
    pack_work: State<'_, PackWork>,
) -> Result<LibrarySettings, String> {
    let new_root = crate::library_paths::default_library_root(&app)?;
    // `None` clears the override, so the root goes back to being *resolved*
    // rather than pinned — it follows `AppStorage::root` from here on (the
    // package's `LocalState` for a Store install, never its redirected AppData).
    relocate_library(&app, &state, &session_active, &pack_work, new_root, None).await
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, session_active, pack_work))]
pub async fn set_library_path(
    state: State<'_, Database>,
    app: AppHandle,
    session_active: State<'_, SessionActive>,
    pack_work: State<'_, PackWork>,
    new_path: String,
) -> Result<LibrarySettings, String> {
    let new_root = normalize_new_path(&new_path)?;
    let override_path = new_root.display().to_string();
    relocate_library(
        &app,
        &state,
        &session_active,
        &pack_work,
        new_root,
        Some(override_path),
    )
    .await
}

/// Moves the library tree to `new_root` (when there is anything to move) and
/// persists the resulting setting. Shared by [`set_library_path`] and
/// [`reset_library_path`], which differ only in where the destination comes
/// from and whether the override is stored or cleared.
async fn relocate_library(
    app: &AppHandle,
    state: &State<'_, Database>,
    session_active: &State<'_, SessionActive>,
    pack_work: &State<'_, PackWork>,
    new_root: PathBuf,
    override_path: Option<String>,
) -> Result<LibrarySettings, String> {
    // Re-checked here even though the frontend also disables the confirm
    // button on `preview.session_active` — a session can start in the gap
    // between showing the preview and the user clicking confirm.
    if session_active.is_active() {
        return Err(
            "cannot change the library path while a session is active — stop the session first"
                .to_owned(),
        );
    }

    let _work = pack_work.begin().await;
    let current_root = library_root(app, state).await?;
    if paths_equal(&current_root, &new_root) {
        return persist(app, state, new_root, override_path).await;
    }

    let old_library_dir = current_root.join("library");
    let new_library_dir = new_root.join("library");
    if paths_nested(&old_library_dir, &new_library_dir) {
        return Err(
            "the new library path can't be inside the current one (or vice versa)".to_owned(),
        );
    }

    if old_library_dir.exists() {
        let (data_size_bytes, _) = tokio::task::spawn_blocking({
            let dir = old_library_dir.clone();
            move || dir_move::dir_stats(&dir)
        })
        .await
        .map_err(|e| format!("library size scan task panicked: {e}"))?;

        let app_for_move = app.clone();
        tokio::task::spawn_blocking(move || {
            let on_progress = move |copied_bytes: u64, total_bytes: u64| {
                let _ = LibraryMoveProgress {
                    copied_bytes,
                    total_bytes,
                }
                .emit(&app_for_move);
            };
            dir_move::move_dir(
                &old_library_dir,
                &new_library_dir,
                data_size_bytes,
                &on_progress,
            )
        })
        .await
        .map_err(|e| format!("library move task panicked: {e}"))??;
    }

    persist(app, state, new_root, override_path).await
}

/// Trims and validates a user/dialog-supplied path. Rejects empty and relative
/// input up front instead of letting it silently resolve against whatever the
/// process's current working directory happens to be.
fn normalize_new_path(new_path: &str) -> Result<PathBuf, String> {
    let trimmed = new_path.trim();
    if trimmed.is_empty() {
        return Err("library path must not be empty".to_owned());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("library path must be an absolute path".to_owned());
    }
    Ok(path)
}

/// Reports the free space on the volume that would host `dir`.
///
/// Deliberately does **not** create `dir`: this runs from
/// [`preview_library_move`], and merely looking at a destination must not leave
/// a folder behind when the user cancels. The volume is the same whether or not
/// the leaf exists, so the probe walks up to the nearest existing ancestor.
async fn free_space_at(dir: &Path) -> Result<u64, String> {
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let probe = nearest_existing(&dir).ok_or_else(|| {
            format!(
                "can't access {} or any of its parents — is the drive connected?",
                dir.display()
            )
        })?;
        Ok(dir_move::free_space_of(&probe))
    })
    .await
    .map_err(|e| format!("disk space check task panicked: {e}"))?
}

/// The first ancestor of `path` (itself included) that exists on disk.
fn nearest_existing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|candidate| candidate.exists())
        .map(Path::to_path_buf)
}

/// Whether both paths live on the same volume, in which case moving between
/// them is a `rename` and needs no free space at the destination.
///
/// Compares the path prefix (the drive letter or UNC share on Windows). A
/// directory junction can defeat that — same drive letter, different volume —
/// so this is advisory only: [`dir_move::move_dir`] attempts the `rename` and falls back
/// to a space-checked copy when it fails, which is the authoritative path.
fn same_volume(a: &Path, b: &Path) -> bool {
    let prefix = |p: &Path| {
        p.components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
    };
    match (prefix(a), prefix(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

async fn persist(
    app: &AppHandle,
    state: &State<'_, Database>,
    new_root: PathBuf,
    override_path: Option<String>,
) -> Result<LibrarySettings, String> {
    let saved = state
        .settings()
        .update_library(LibrarySettings {
            library_path: override_path,
        })
        .await
        .map_err(command_error)?;
    // Repoint the process-wide pack loader (and drop its cache, which holds
    // absolute paths + open file handles resolved against the old root) so a
    // session started right after this without an app restart still finds
    // its packs. Only the HOOK path re-resolves the root itself per-session;
    // OCR sessions go through this shared loader.
    if let Some(loader) = app.try_state::<Arc<ZipVoicePackLoader>>() {
        loader.relocate(new_root);
    }
    Ok(saved)
}

/// Canonicalizes both sides when it can. A destination that doesn't exist yet
/// can't be canonicalized, so either side may fall back to the raw path — still
/// correct for the common case of comparing an existing root against itself.
fn canonical_pair(a: &Path, b: &Path) -> (PathBuf, PathBuf) {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => (a.to_path_buf(), b.to_path_buf()),
    }
}

/// Compares two paths for the "already there, nothing to do" case.
fn paths_equal(a: &Path, b: &Path) -> bool {
    let (a, b) = canonical_pair(a, b);
    a == b
}

/// Whether `a` and `b` are the same path or one contains the other — moving a
/// directory into (or out from under) itself is nonsensical, and `fs::rename`
/// would either no-op or corrupt the tree depending on which side is which.
fn paths_nested(a: &Path, b: &Path) -> bool {
    let (a, b) = canonical_pair(a, b);
    a == b || a.starts_with(&b) || b.starts_with(&a)
}

/// Blocking: whether `dir` exists and has at least one entry in it.
fn dir_has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    // ---- normalize_new_path ----

    #[test]
    fn normalize_new_path_rejects_empty_and_relative() {
        assert!(normalize_new_path("").is_err());
        assert!(normalize_new_path("   ").is_err());
        assert!(normalize_new_path("relative/path").is_err());
    }

    #[test]
    fn normalize_new_path_trims_and_accepts_absolute() {
        let root = tempfile::tempdir().unwrap();
        let abs = root.path().display().to_string();
        let padded = format!("  {abs}  ");
        let normalized = normalize_new_path(&padded).unwrap();
        assert_eq!(normalized, PathBuf::from(&abs));
    }

    // ---- paths_equal / paths_nested / canonical_pair ----

    #[test]
    fn paths_equal_compares_canonical_forms() {
        let root = tempfile::tempdir().unwrap();
        assert!(paths_equal(root.path(), root.path()));
        // A non-existent path can't be canonicalized, so it falls back to the
        // raw comparison — still correct when both sides are identical.
        let missing = root.path().join("does-not-exist");
        assert!(paths_equal(&missing, &missing));
        assert!(!paths_equal(root.path(), &missing));
    }

    #[test]
    fn paths_nested_detects_containment_both_directions() {
        let root = tempfile::tempdir().unwrap();
        let child = root.path().join("library");
        std::fs::create_dir(&child).unwrap();
        assert!(paths_nested(root.path(), &child), "child inside parent");
        assert!(paths_nested(&child, root.path()), "parent inside child");
        assert!(paths_nested(root.path(), root.path()), "identical paths");

        let sibling = tempfile::tempdir().unwrap();
        assert!(
            !paths_nested(root.path(), sibling.path()),
            "unrelated trees are not nested"
        );
    }

    // ---- same_volume ----

    #[test]
    fn same_volume_compares_the_leading_component() {
        if cfg!(windows) {
            assert!(same_volume(
                Path::new(r"C:\Users\a\library"),
                Path::new(r"C:\Users\b\other")
            ));
            assert!(same_volume(
                Path::new(r"c:\Users\a"),
                Path::new(r"C:\Users\b")
            ));
            assert!(!same_volume(
                Path::new(r"C:\Users\a"),
                Path::new(r"D:\Users\b")
            ));
        } else {
            assert!(same_volume(Path::new("/a/b"), Path::new("/a/c")));
        }
        assert!(!same_volume(Path::new(""), Path::new("")));
    }

    // ---- nearest_existing ----

    #[test]
    fn nearest_existing_walks_up_to_an_existing_ancestor() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("a").join("b").join("c");
        let found = nearest_existing(&missing).expect("root's tempdir exists");
        assert_eq!(found, root.path());
    }

    // ---- dir_has_entries ----

    #[test]
    fn dir_has_entries_distinguishes_empty_missing_and_populated() {
        let root = tempfile::tempdir().unwrap();
        let empty = root.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(!dir_has_entries(&empty));

        let missing = root.path().join("missing");
        assert!(!dir_has_entries(&missing));

        touch(&empty, "f.txt", b"x");
        assert!(dir_has_entries(&empty));
    }
}
