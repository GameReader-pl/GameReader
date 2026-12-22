use async_trait::async_trait;

use crate::session::SessionError;
use crate::{SubtitleId, SubtitlesFile, VoicePackId};

/// A voice pack loaded for a session: subtitles parsed into memory, audio read on
/// demand from the still-open archive (packs can be multiple GB, so nothing else is
/// held in memory).
#[async_trait]
pub trait LoadedVoicePack: Send + Sync {
    /// Returns the installed pack's stable id.
    fn voice_pack_id(&self) -> VoicePackId;

    /// Returns the parsed subtitle index. Held in memory for the session's lifetime.
    fn subtitles(&self) -> &SubtitlesFile;

    /// Reads the encoded (Opus) audio clip for a subtitle id from the open archive.
    async fn read_clip(&self, id: &SubtitleId) -> Result<Vec<u8>, SessionError>;
}
