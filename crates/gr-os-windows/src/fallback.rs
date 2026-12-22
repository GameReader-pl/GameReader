use std::path::{Path, PathBuf};

use gr_core::{AudioDucking, DuckingScope, PlatformCapabilities};

/// Non-Windows builds compile this crate only so shared facades can depend on
/// one path; the real Windows integrations are not available here.
#[must_use]
pub fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        hooks_supported: false,
        portal_capture_supported: false,
        capture_devices_supported: false,
        audio_ducking_supported: false,
        external_overlay_supported: false,
        external_overlay_reason: Some(
            "the Windows platform adapter is not active on this target".to_owned(),
        ),
    }
}

/// No-op stand-in used on non-Windows targets so the workspace compiles everywhere.
/// Ducking only has an effect on Windows.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsAudioDucking;

impl WindowsAudioDucking {
    #[must_use]
    pub fn new(_scope: DuckingScope, _journal_path: Option<PathBuf>) -> Self {
        Self
    }
}

impl AudioDucking for WindowsAudioDucking {
    fn duck(&self, _level: f32) {}

    fn restore(&self) {}
}

/// No-op counterpart to the Windows crash-recovery replay: nothing is ever ducked here,
/// so nothing is ever owed.
pub fn recover_ducked_volumes(_path: &Path) {}

/// Package identity is a Windows concept: other platforms always run as a classic install.
///
/// # Errors
///
/// Never fails; the `Result` mirrors the Windows signature.
pub fn package_local_state_dir() -> Result<Option<PathBuf>, String> {
    Ok(None)
}
