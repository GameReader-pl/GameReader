use std::path::PathBuf;

use crate::session::{DetectedSubtitle, SessionId, SessionStatus};
use crate::SubtitleId;

/// Receives session lifecycle and playback events (session -> UI seam). Implemented by
/// the presentation layer (e.g. forwarding to the frontend).
pub trait SessionEventSink: Send + Sync {
    /// Notify the UI that the session status changed (e.g. `Listening` /
    /// `Stopped`).
    fn status_changed(&self, status: SessionStatus);

    /// Forward a raw provider detection to the UI (debug / dev preview).
    fn subtitle_detected(&self, detected: DetectedSubtitle);

    /// Notify the UI that the audio engine accepted a clip for `id`.
    ///
    /// `e2e_ms` measures from the first recognizing frame to audio-engine
    /// acceptance. It is absent when the provider has no capture timestamp.
    fn clip_played(&self, id: SubtitleId, text: String, speed: f32, e2e_ms: Option<f64>);

    /// Forward a provider-side error message to the UI.
    fn provider_error(&self, message: String);

    /// Notify the UI that a session has begun. The default is a no-op so
    /// existing sinks (and tests) keep compiling unchanged. The presentation
    /// layer uses this to publish the session id and the per-session log file
    /// path so a freshly-built UI can re-hydrate the session log viewer.
    fn session_started(&self, _session_id: SessionId, _log_path: PathBuf) {}

    /// Notify the UI that a session has ended. The default is a no-op. Used
    /// by the session log viewer to mark the session as finished.
    fn session_ended(&self, _session_id: SessionId) {}
}
