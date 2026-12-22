use std::sync::Arc;

use async_trait::async_trait;

use crate::session::{LoadedVoicePack, SessionError};
use crate::VoicePack;

/// Loads a voice pack's contents for playback, keeping a handle to the archive open.
///
/// Returns an `Arc` so an implementation can hold a shared, cached instance
/// (parsing a large pack's zip central directory + `subtitles.json` once per
/// app run) and hand the same `Arc` back on every later `load` of that pack.
#[async_trait]
pub trait VoicePackLoader: Send + Sync {
    /// Opens (or returns the cached handle for) the voice pack archive.
    async fn load(&self, pack: &VoicePack) -> Result<Arc<dyn LoadedVoicePack>, SessionError>;
}
