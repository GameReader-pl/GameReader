use serde::{Deserialize, Serialize};
use specta::Type;

/// Identifier of the TTS provider that authored the voice pack (e.g.
/// `ElevenLabs`, `Azure`). Author-supplied, never validated against a
/// provider catalogue — surfaced on the pack details page as a display hint.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct TtsEngine(String);

impl TtsEngine {
    /// Wraps any string-shaped value. Callers must enforce non-emptiness at
    /// their own boundary.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
