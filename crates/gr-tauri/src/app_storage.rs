//! Where this installation of GameReader keeps its files.
//!
//! A classic (NSIS/MSI) install uses Tauri's ordinary per-user directories. A Microsoft Store
//! (MSIX) install cannot: files it creates under `AppData` are redirected into a
//! package-private location that only GameReader itself sees, so a hooked game could not
//! load a plugin from the voice-pack library and Explorer could not open the library or the
//! session logs. A Store install therefore roots everything in the package's `LocalState`
//! folder — a real directory every process of the user can read. Every path the app derives
//! comes from [`AppStorage`], so the two layouts differ in exactly one place.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gr_hook::{CopiedPayloads, InPlacePayloads, PayloadPublisher};
use tauri::{AppHandle, Manager};

/// Name of the app's private data folder (settings database, session logs, duck journal)
/// under the storage root. Separate from the voice-pack library, which may be moved.
const DATA_DIR_NAME: &str = "gamereader";

/// How this copy of GameReader was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// NSIS/MSI installer or a development build: no package identity.
    Classic,
    /// Microsoft Store (MSIX) package.
    StorePackage {
        /// Where Store builds before this layout really kept their data: Tauri's
        /// `app_data_dir` as redirected by MSIX into the package's own
        /// `LocalCache\Roaming`. Moved to the new root once, see
        /// `crate::storage_migration`. Deliberately the redirected folder and not the
        /// merged `%APPDATA%` view the package sees, which would also show (and let us move)
        /// a classic install's data.
        legacy_root: PathBuf,
    },
}

/// The parts of a Store install's legacy data that move to the new root as a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyEntry {
    /// The private data folder: settings database, session logs, duck journal.
    DataDir,
    /// The default voice-pack library.
    Library,
}

impl LegacyEntry {
    pub const ALL: [Self; 2] = [Self::DataDir, Self::Library];

    /// The entry's folder name under a storage root.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::DataDir => DATA_DIR_NAME,
            Self::Library => "library",
        }
    }
}

/// The resolved storage layout, managed as app state from the first moment of setup.
#[derive(Debug, Clone)]
pub struct AppStorage {
    kind: InstallKind,
    root: PathBuf,
    /// Parent of [`Self::data_dir`]: `root`, unless a Store migration of the data folder
    /// failed this run and it is used where it still is.
    data_root: PathBuf,
    /// Same as `data_root`, for the default voice-pack library.
    library_root: PathBuf,
    log_dir: PathBuf,
    detection_warning: Option<String>,
}

impl AppStorage {
    /// Picks the layout for the running process.
    pub fn detect(app: &AppHandle) -> Result<Self, String> {
        let paths = app.path();
        let app_data_dir = paths
            .app_data_dir()
            .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
        let detection_warning = match gr_os::packaged_storage_root() {
            Ok(Some(local_state)) => {
                let roaming = paths
                    .data_dir()
                    .map_err(|e| format!("failed to resolve roaming data dir: {e}"))?;
                let legacy_root = redirected_app_data_dir(&local_state, &roaming, &app_data_dir);
                return Ok(Self::store_package(local_state, legacy_root));
            }
            Ok(None) => None,
            Err(reason) => Some(reason),
        };
        let log_dir = paths
            .app_log_dir()
            .map_err(|e| format!("failed to resolve app log dir: {e}"))?;
        let mut storage = Self::classic(app_data_dir, log_dir);
        storage.detection_warning = detection_warning;
        Ok(storage)
    }

    /// Layout of a classic install rooted at Tauri's directories.
    pub fn classic(app_data_dir: PathBuf, log_dir: PathBuf) -> Self {
        Self {
            kind: InstallKind::Classic,
            data_root: app_data_dir.clone(),
            library_root: app_data_dir.clone(),
            root: app_data_dir,
            log_dir,
            detection_warning: None,
        }
    }

    /// Layout of a Store install rooted at the package's `LocalState` folder.
    pub fn store_package(local_state: PathBuf, legacy_root: PathBuf) -> Self {
        Self {
            kind: InstallKind::StorePackage { legacy_root },
            log_dir: local_state.join("logs"),
            data_root: local_state.clone(),
            library_root: local_state.clone(),
            root: local_state,
            detection_warning: None,
        }
    }

    pub fn kind(&self) -> &InstallKind {
        &self.kind
    }

    /// The storage root: where a fresh install keeps everything below.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The default voice-pack library root (used when no override is set).
    pub fn default_library_root(&self) -> &Path {
        &self.library_root
    }

    /// The settings database, session logs and duck journal live under here. Deliberately
    /// independent of the user-configurable library path (see `crate::library_paths`): the
    /// database that stores that setting can't itself live where the setting points.
    pub fn data_dir(&self) -> PathBuf {
        self.data_root.join(DATA_DIR_NAME)
    }

    /// Per-session log files, flat (`<sessions_dir>/session-<id>.log.jsonl`).
    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir().join("sessions")
    }

    /// Where outstanding ducked volumes are mirrored so a hard kill is recoverable.
    pub fn duck_journal_path(&self) -> PathBuf {
        self.data_dir().join("duck-journal.json")
    }

    /// Rotated application logs.
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    /// Why package detection could not decide, when it fell back to the classic layout.
    /// Detection runs before logging, so setup logs this once logging is up.
    pub fn detection_warning(&self) -> Option<&str> {
        self.detection_warning.as_deref()
    }

    /// Keeps using `entry` where a Store build before this layout left it, for this run.
    /// Called when moving it failed: nothing is then created at the new location, so the
    /// next start finds it absent and retries the move instead of skipping it forever.
    pub fn keep_legacy(&mut self, entry: LegacyEntry) {
        let InstallKind::StorePackage { legacy_root } = &self.kind else {
            return;
        };
        let legacy_root = legacy_root.clone();
        match entry {
            LegacyEntry::DataDir => self.data_root = legacy_root,
            LegacyEntry::Library => self.library_root = legacy_root,
        }
    }

    /// How hook payloads reach the game. A classic install's files are readable by any
    /// process of the user. A Store install's runtime and injector sit in `WindowsApps`,
    /// which only package processes may read, so they are copied into `LocalState`.
    pub fn hook_payloads(&self) -> Arc<dyn PayloadPublisher> {
        match self.kind {
            InstallKind::Classic => Arc::new(InPlacePayloads),
            InstallKind::StorePackage { .. } => {
                Arc::new(CopiedPayloads::new(self.root.join("hook")))
            }
        }
    }
}

/// Where MSIX really puts what a package writes under `%APPDATA%`:
/// `%LOCALAPPDATA%\Packages\<family>\LocalCache\Roaming\<same relative path>`. The package
/// folder is `LocalState`'s parent.
fn redirected_app_data_dir(local_state: &Path, roaming: &Path, app_data_dir: &Path) -> PathBuf {
    let package_dir = local_state.parent().unwrap_or(local_state);
    let relative = app_data_dir
        .strip_prefix(roaming)
        .unwrap_or_else(|_| app_data_dir.file_name().map_or(app_data_dir, Path::new));
    package_dir
        .join("LocalCache")
        .join("Roaming")
        .join(relative)
}

/// The managed [`AppStorage`]. Managed first thing in setup, before anything that could ask.
pub fn of(app: &AppHandle) -> tauri::State<'_, AppStorage> {
    app.state::<AppStorage>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn classic_layout_keeps_tauri_directories() {
        let storage = AppStorage::classic(
            PathBuf::from(r"C:\Users\u\AppData\Roaming\pl.gamereader"),
            PathBuf::from(r"C:\Users\u\AppData\Local\pl.gamereader\logs"),
        );

        assert_eq!(storage.kind(), &InstallKind::Classic);
        assert_eq!(
            storage.data_dir(),
            Path::new(r"C:\Users\u\AppData\Roaming\pl.gamereader\gamereader")
        );
        assert_eq!(
            storage.log_dir(),
            Path::new(r"C:\Users\u\AppData\Local\pl.gamereader\logs")
        );
    }

    #[test]
    fn store_layout_roots_everything_in_local_state() {
        let local_state =
            PathBuf::from(r"C:\Users\u\AppData\Local\Packages\pl.gamereader_x\LocalState");
        let storage = AppStorage::store_package(
            local_state.clone(),
            PathBuf::from(r"C:\Users\u\AppData\Roaming\pl.gamereader"),
        );

        assert_eq!(storage.root(), local_state);
        assert_eq!(storage.default_library_root(), local_state);
        assert!(storage.data_dir().starts_with(&local_state));
        assert!(storage.sessions_dir().starts_with(&local_state));
        assert!(storage.duck_journal_path().starts_with(&local_state));
        assert!(storage.log_dir().starts_with(&local_state));
    }

    #[test]
    #[cfg(windows)]
    fn legacy_data_is_read_from_the_package_redirection_not_the_merged_view() {
        let legacy = redirected_app_data_dir(
            Path::new(r"C:\Users\u\AppData\Local\Packages\pl.gamereader_x\LocalState"),
            Path::new(r"C:\Users\u\AppData\Roaming"),
            Path::new(r"C:\Users\u\AppData\Roaming\pl.gamereader"),
        );

        assert_eq!(
            legacy,
            Path::new(
                r"C:\Users\u\AppData\Local\Packages\pl.gamereader_x\LocalCache\Roaming\pl.gamereader"
            )
        );
    }

    #[test]
    fn a_failed_migration_keeps_that_entry_at_its_legacy_location() {
        let local_state = PathBuf::from(r"C:\Packages\gr\LocalState");
        let legacy = PathBuf::from(r"C:\Packages\gr\LocalCache\Roaming\pl.gamereader");
        let mut storage = AppStorage::store_package(local_state.clone(), legacy.clone());

        storage.keep_legacy(LegacyEntry::DataDir);

        assert_eq!(storage.data_dir(), legacy.join("gamereader"));
        assert_eq!(storage.default_library_root(), local_state);
        assert!(storage.log_dir().starts_with(&local_state));
    }

    #[test]
    fn classic_layout_ignores_keep_legacy() {
        let mut storage = AppStorage::classic(PathBuf::from("data"), PathBuf::from("logs"));

        storage.keep_legacy(LegacyEntry::Library);

        assert_eq!(storage.default_library_root(), Path::new("data"));
    }

    #[test]
    fn store_layout_publishes_hook_payloads_into_local_state() {
        let src = tempfile::tempdir().unwrap();
        let local_state = tempfile::tempdir().unwrap();
        let dll = src.path().join("gr_hook_runtime_x64.dll");
        std::fs::write(&dll, b"runtime").unwrap();
        let storage =
            AppStorage::store_package(local_state.path().to_path_buf(), src.path().to_path_buf());

        let published = storage.hook_payloads().publish(&dll).unwrap();

        assert!(published.starts_with(local_state.path().join("hook")));
    }

    #[test]
    fn classic_layout_uses_hook_payloads_in_place() {
        let storage = AppStorage::classic(PathBuf::from("data"), PathBuf::from("logs"));
        let dll = Path::new(r"C:\Program Files\GameReader\hook\runtime\gr_hook_runtime_x64.dll");

        assert_eq!(storage.hook_payloads().publish(dll).unwrap(), dll);
    }
}
