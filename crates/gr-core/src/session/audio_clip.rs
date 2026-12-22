use crate::SubtitleId;

/// An encoded (Opus) audio clip resolved for a subtitle, handed to the audio engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioClip {
    /// Subtitle the clip plays for. Used as the audio engine's per-clip label
    /// and for log correlation with the detection event.
    pub id: SubtitleId,
    /// Raw encoded audio bytes (Ogg Opus).
    pub bytes: Vec<u8>,
}
