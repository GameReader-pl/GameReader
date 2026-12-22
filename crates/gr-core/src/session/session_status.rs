use serde::{Deserialize, Serialize};
use specta::Type;

/// Lifecycle of a game session, surfaced to the UI as it progresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum SessionStatus {
    /// No session has been started yet (or the previous one stopped cleanly).
    Idle,
    /// Loading the chosen voice pack archive.
    LoadingVoicePack,
    /// Initializing the audio output device.
    InitializingAudio,
    /// Session is running and listening for subtitles.
    Listening,
    /// Session stopped cleanly.
    Stopped,
    /// Session failed; UI surfaces `reason` to the user.
    Failed {
        /// Human-readable failure reason.
        reason: String,
    },
}
