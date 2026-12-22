use std::path::{Path, PathBuf};
use std::sync::Arc;

use gr_core::{AudioDucking, DuckingScope};

#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Default, Clone, Copy)]
struct NoopDucking;

impl AudioDucking for NoopDucking {
    fn duck(&self, _level: f32) {}

    fn restore(&self) {}
}

/// Builds the ducker for a session. Linux deliberately returns a no-op; the
/// capability report tells the UI not to offer ducking there.
#[must_use]
pub fn new_audio_ducking(
    scope: DuckingScope,
    journal_path: Option<PathBuf>,
) -> Arc<dyn AudioDucking> {
    #[cfg(windows)]
    {
        Arc::new(gr_os_windows::WindowsAudioDucking::new(scope, journal_path))
    }
    #[cfg(not(windows))]
    {
        let _ = (scope, journal_path);
        Arc::new(NoopDucking)
    }
}

/// Replays any ducked volumes left behind by a hard kill. A no-op where
/// ducking is unavailable.
pub fn recover_ducked_volumes(path: &Path) {
    #[cfg(windows)]
    {
        gr_os_windows::recover_ducked_volumes(path);
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}
