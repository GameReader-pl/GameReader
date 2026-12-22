use std::path::PathBuf;

use gr_core::{
    DetectedSubtitle, SessionEventSink, SessionId, SessionStatus, SubtitleId, SubtitleSource,
    VoicePackId,
};
use gr_logging::TRANSCRIPT_TARGET;
use gr_session::GameSession;
use serde::Serialize;
use specta::Type;
use tauri::async_runtime::Mutex;
use tauri::AppHandle;
use tauri_specta::Event;

use crate::portal_lifecycle::{PortalAdmission, PortalRelease, PortalReleaseSink};

/// Managed Tauri state holding the single active session (if any).
pub type SharedSession = Mutex<Option<ActiveSession>>;

/// Wrapper around the live `GameSession` that also keeps the per-session log
/// writer alive. Dropping the wrapper drops the guard, which flushes the
/// JSONL file and removes the entry from the global registry.
pub struct ActiveSession {
    pub session: GameSession,
    pub log_guard: gr_logging::SessionLogGuard,
    /// Native admission for this session start. It carries the exact portal
    /// handle when one was consumed, and its generation proves teardown still
    /// owns the current start before releasing or clearing the idle gate.
    /// Native teardown releases the handle only after the OCR provider has
    /// stopped, independent of the frontend/webview lifetime.
    pub admission: PortalAdmission,
}

impl ActiveSession {
    pub fn session_id(&self) -> SessionId {
        self.session.session_id()
    }

    pub fn log_path(&self) -> PathBuf {
        self.log_guard.path().to_path_buf()
    }
}

#[must_use]
pub fn new_shared_session() -> SharedSession {
    Mutex::new(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_shared_session_starts_empty() {
        let shared = new_shared_session();
        let guard = shared
            .try_lock()
            .expect("freshly created mutex is unlocked");
        assert!(guard.is_none());
    }
}

/// Snapshot of the live session's identity, returned by `get_session_state` so the
/// frontend can re-hydrate its UI after a navigation or remount.
#[derive(Debug, Clone, Serialize, Type)]
pub struct SessionState {
    pub status: SessionStatus,
    pub voice_pack_id: VoicePackId,
    /// Human-readable name of the active voice pack, surfaced to the tray menu.
    pub voice_pack_name: String,
    pub source: SubtitleSource,
    /// Unique id for the live session, minted at `start_session`. Used by the
    /// frontend to fetch the per-session log file via `read_session_log`.
    pub session_id: SessionId,
    /// Absolute path of the per-session JSONL log file. Sent to the UI so a
    /// freshly-built webview can re-hydrate the log viewer after navigation.
    pub log_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct SessionStatusChanged(pub SessionStatus);

#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct SubtitleDetected {
    pub text: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct ClipPlayed {
    pub id: SubtitleId,
    pub text: String,
    pub speed: f32,
}

#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct ProviderError {
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct VolumeChanged {
    pub volume: u8,
}

/// Emitted when a session begins. The UI seeds its log viewer from the
/// included `log_path` so a freshly-built webview can render the session's
/// full history.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct SessionStarted {
    pub session_id: SessionId,
    pub log_path: PathBuf,
}

/// Emitted when a session ends. The UI marks the session as finished in the
/// log viewer (no more live events).
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct SessionEnded {
    pub session_id: SessionId,
}

/// Emitted after native teardown or a failed start releases the portal handle
/// that session consumed.
///
/// `error` is a bounded compositor-close failure; the handle is invalid either
/// way, so the UI must clear exactly `id` and require a fresh selection.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct PortalCaptureReleased {
    pub id: String,
    pub error: Option<String>,
}

/// Emits the terminal frontend event after the native lifecycle released an
/// exact consumed portal handle. Logging and event emission live here so the
/// portal lifecycle stays Tauri-free and its rollback/stop ordering is unit
/// testable with a fake sink.
#[derive(Debug, Clone)]
pub(crate) struct TauriPortalReleaseSink {
    app: AppHandle,
}

impl TauriPortalReleaseSink {
    pub(crate) fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl PortalReleaseSink for TauriPortalReleaseSink {
    fn released(&self, release: &PortalRelease, reason: &'static str) {
        if let Some(error) = &release.error {
            tracing::warn!(
                id = %release.id,
                %error,
                reason,
                "failed to close the owned portal capture source"
            );
        } else {
            tracing::info!(
                id = %release.id,
                closed = release.closed,
                reason,
                "released the owned portal capture source"
            );
        }
        if let Err(error) = (PortalCaptureReleased {
            id: release.id.clone(),
            error: release.error.clone(),
        })
        .emit(&self.app)
        {
            tracing::warn!(%error, "failed to emit portal capture release event");
        }
    }
}

/// Forwards [`SessionEventSink`] callbacks to the frontend as tauri-specta events. This
/// keeps `gr-session`/`gr-core` free of any Tauri dependency.
#[derive(Debug, Clone)]
pub struct TauriEventSink {
    app: AppHandle,
}

impl TauriEventSink {
    #[must_use]
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl SessionEventSink for TauriEventSink {
    fn status_changed(&self, status: SessionStatus) {
        tracing::info!(source = "tauri-event-sink", status = ?status, "session status changed");
        let _ = SessionStatusChanged(status).emit(&self.app);
    }

    fn subtitle_detected(&self, detected: DetectedSubtitle) {
        // Transcript, not diagnostics: the session page shows these lines to
        // the user, so they must reach the session log at release defaults.
        // The message string is what the log viewer keys its rows on.
        tracing::info!(
            target: TRANSCRIPT_TARGET,
            text = %detected.text,
            confidence = gr_core::round2(f64::from(detected.confidence)),
            roi = detected.roi_name.as_deref().unwrap_or(""),
            "subtitle detected"
        );
        let _ = SubtitleDetected {
            text: detected.text,
            confidence: detected.confidence,
        }
        .emit(&self.app);
    }

    fn clip_played(&self, id: SubtitleId, text: String, speed: f32, e2e_ms: Option<f64>) {
        tracing::info!(
            target: TRANSCRIPT_TARGET,
            subtitle_id = id.as_str(),
            text = %text,
            speed = gr_core::round2(f64::from(speed)),
            e2e_ms = e2e_ms.map(gr_core::round2),
            "clip played"
        );
        let _ = ClipPlayed { id, text, speed }.emit(&self.app);
    }

    fn provider_error(&self, message: String) {
        tracing::warn!(source = "tauri-event-sink", error = %message, "session provider error");
        let _ = ProviderError { message }.emit(&self.app);
    }

    fn session_started(&self, session_id: SessionId, log_path: PathBuf) {
        tracing::info!(
            source = "tauri-event-sink",
            session_id = %session_id,
            log_path = %log_path.display(),
            "session started"
        );
        let _ = SessionStarted {
            session_id,
            log_path,
        }
        .emit(&self.app);
    }

    fn session_ended(&self, session_id: SessionId) {
        tracing::info!(
            source = "tauri-event-sink",
            session_id = %session_id,
            "session ended"
        );
        let _ = SessionEnded { session_id }.emit(&self.app);
    }
}
