use std::sync::Arc;

use async_trait::async_trait;

use crate::session::{DetectionSink, SessionError};
use crate::CaptureTarget;

/// Detects subtitles appearing in the game and pushes them to a sink.
/// Implementations (OCR, HOOK) run until their task is aborted.
#[async_trait]
pub trait SubtitleProvider: Send + Sync {
    /// Starts the provider's detection loop. Returns when the provider
    /// shuts down (via [`Self::stop`] or task abort).
    async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError>;

    /// Prepare the provider with session-level context that is not part of the
    /// port signature (currently: the chosen `CaptureTarget` for OCR sessions).
    /// Implementations that don't care about the target use a no-op default;
    /// `OcrSubtitleProvider` uses this to pin its monitor/window handle before
    /// the producer task starts.
    async fn prepare(&self, _capture_target: &CaptureTarget) -> Result<(), SessionError> {
        Ok(())
    }

    /// Request a cooperative shutdown so `run` unblocks and its background
    /// tasks exit cleanly. The session calls this before aborting the producer
    /// task, giving implementations a chance to stop capture loops and release
    /// resources (e.g. OCR frees its capture/inference tasks so they don't leak
    /// past session stop). Implementations that need no cooperative teardown use
    /// the no-op default; the session still aborts as a fallback.
    async fn stop(&self) {}
}
