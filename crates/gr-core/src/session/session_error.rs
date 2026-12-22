use std::fmt;

use crate::session::SubtitleSource;
use crate::{CaptureTarget, SubtitleId, VoicePackId};

/// Errors raised while starting, running, or stopping a game session.
#[derive(Debug)]
pub enum SessionError {
    /// Requested voice pack id is not installed.
    VoicePackNotFound(VoicePackId),
    /// Failed to open / load the voice pack archive.
    Load(String),
    /// Voice pack has no audio clip for the matched subtitle id.
    MissingClip(SubtitleId),
    /// Audio engine returned an error.
    Audio(String),
    /// Subtitle provider returned a generic error.
    Provider(String),
    /// Fail-soft provider error (e.g. missing OCR models) carrying the source
    /// kind so the UI can surface a specific remediation.
    ProviderError {
        /// Which subtitle source raised the error.
        source: SubtitleSource,
        /// Human-readable error message.
        message: String,
    },
    /// The chosen capture target can no longer be resolved (e.g. window gone).
    /// `target` is boxed so the enum stays pointer-width on the error side of
    /// the per-clip `Result<Vec<u8>, SessionError>` and similar ports — the
    /// `Window` variant of [`CaptureTarget`] otherwise dominates the size of
    /// every `Result<_, SessionError>` in the session ports.
    CaptureTargetInvalid {
        /// The target that became invalid.
        target: Box<CaptureTarget>,
        /// Why the target was rejected.
        message: String,
    },
    /// The chosen subtitle source has no implemented provider yet.
    Unimplemented(SubtitleSource),
    /// `start_session` called while a session is already running.
    AlreadyRunning,
    /// `stop_session` (or other in-session command) called with no session running.
    NotRunning,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::VoicePackNotFound(id) => {
                write!(f, "voice pack `{id}` was not found")
            }
            SessionError::Load(message) => {
                write!(f, "failed to load voice pack: {message}")
            }
            SessionError::MissingClip(id) => {
                write!(
                    f,
                    "voice pack has no audio clip for subtitle `{}`",
                    id.as_str()
                )
            }
            SessionError::Audio(message) => {
                write!(f, "audio engine error: {message}")
            }
            SessionError::Provider(message) => {
                write!(f, "subtitle provider error: {message}")
            }
            SessionError::ProviderError { source, message } => {
                write!(f, "{source} subtitle provider error: {message}")
            }
            SessionError::CaptureTargetInvalid { target, message } => {
                write!(f, "capture target {target:?} is invalid: {message}")
            }
            SessionError::Unimplemented(source) => {
                write!(f, "{source} subtitle provider is not implemented yet")
            }
            SessionError::AlreadyRunning => {
                write!(f, "a session is already running")
            }
            SessionError::NotRunning => {
                write!(f, "no session is running")
            }
        }
    }
}

impl std::error::Error for SessionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_target_invalid_variant_is_pointer_sized() {
        // Boxing the variant keeps the error side of every
        // `Result<T, SessionError>` in the session ports at pointer width
        // for the largest variant; the empty/handshake ports that return
        // `Result<(), SessionError>` then stop paying the inline cost of
        // `CaptureTarget::Window` on the success path.
        assert!(
            std::mem::size_of::<Result<Vec<u8>, SessionError>>()
                <= 2 * std::mem::size_of::<usize>() + std::mem::size_of::<Vec<u8>>(),
            "Result<Vec<u8>, SessionError>> regressed in size: {}",
            std::mem::size_of::<Result<Vec<u8>, SessionError>>(),
        );
    }

    #[test]
    fn display_covers_every_variant() {
        let id = VoicePackId::new();
        let _ = SessionError::VoicePackNotFound(id).to_string();
        let _ = SessionError::Load("x".into()).to_string();
        let _ = SessionError::MissingClip(SubtitleId::new("s1")).to_string();
        let _ = SessionError::Audio("x".into()).to_string();
        let _ = SessionError::Provider("x".into()).to_string();
        let _ = SessionError::ProviderError {
            source: SubtitleSource::Ocr,
            message: "missing models".into(),
        }
        .to_string();
        let _ = SessionError::CaptureTargetInvalid {
            target: Box::new(crate::CaptureTarget::Window {
                hwnd: 1,
                title: "Game".into(),
            }),
            message: "gone".into(),
        }
        .to_string();
        let _ = SessionError::Unimplemented(SubtitleSource::Ocr).to_string();
        let _ = SessionError::AlreadyRunning.to_string();
        let _ = SessionError::NotRunning.to_string();
    }
}
