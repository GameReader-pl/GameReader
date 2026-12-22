//! Package identity of the running process — whether GameReader was installed from the
//! Microsoft Store (MSIX) — and the per-user storage such an install should use.
//!
//! `unsafe` is needed for the one raw Win32 probe (`GetCurrentPackageFamilyName`); the
//! WinRT storage lookup is safe.
#![allow(unsafe_code)]

use std::path::PathBuf;

use windows::Storage::ApplicationData;
use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

/// The package's own local data folder (`%LOCALAPPDATA%\Packages\<family>\LocalState`), or
/// `Ok(None)` when the process has no package identity (a classic NSIS/MSI install,
/// `tauri dev`).
///
/// A packaged app must keep files that other processes open — a game loading a hook plugin,
/// Explorer showing the voice-pack library — here rather than under `AppData`: writes there
/// are silently redirected into a package-private location that only the app itself sees.
/// This folder is a real directory, readable by every process of the user, and still removed
/// with the app on uninstall.
///
/// # Errors
///
/// Returns a description when the identity probe gives an unexpected answer or a packaged
/// process cannot resolve its `LocalState`. This runs before logging is up, so it does not
/// log; the caller falls back to the classic layout and reports the reason once it can.
pub fn package_local_state_dir() -> Result<Option<PathBuf>, String> {
    if !has_package_identity()? {
        return Ok(None);
    }
    ApplicationData::Current()
        .and_then(|data| data.LocalFolder())
        .and_then(|folder| folder.Path())
        .map(|path| Some(PathBuf::from(path.to_os_string())))
        .map_err(|error| {
            format!("packaged, but the package's LocalState folder is unavailable: {error}")
        })
}

fn has_package_identity() -> Result<bool, String> {
    let mut length: u32 = 0;
    // SAFETY: a null buffer with a zero length is the documented way to probe; the call only
    // writes the required length through the valid `length` pointer.
    let result = unsafe { GetCurrentPackageFamilyName(&mut length, None) };
    match result {
        APPMODEL_ERROR_NO_PACKAGE => Ok(false),
        ERROR_INSUFFICIENT_BUFFER => Ok(true),
        other => Err(format!(
            "unexpected package identity probe result (code {})",
            other.0
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runner_has_no_package_identity() {
        assert_eq!(
            package_local_state_dir(),
            Ok(None),
            "cargo test runs unpackaged, so it must be treated as a classic install"
        );
    }
}
