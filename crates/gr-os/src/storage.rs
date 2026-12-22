use std::path::PathBuf;

/// Returns the package-private storage root when the process runs from a
/// packaged install whose ordinary AppData paths are redirected.
///
/// Windows returns the Microsoft Store package's `LocalState`. Linux returns
/// `None`: a Flatpak's `$XDG_DATA_HOME` already lives inside the per-app
/// sandbox (`~/.var/app/<id>/data`), so Tauri's directories are the correct
/// root and there is no second layout to migrate.
///
/// # Errors
///
/// Returns the Windows package-identity probe failure; callers fall back to the
/// classic layout and log it.
pub fn packaged_storage_root() -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        gr_os_windows::package_local_state_dir()
    }
    #[cfg(not(windows))]
    {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_uses_tauri_directories_inside_the_flatpak_sandbox() {
        if cfg!(target_os = "linux") {
            assert_eq!(packaged_storage_root().unwrap(), None);
        }
    }
}
