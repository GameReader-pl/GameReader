use crate::session::DetectedSubtitle;

/// Receives subtitle detections from a provider (provider -> session seam). Kept sync
/// and infrastructure-free so the domain does not depend on an async runtime.
pub trait DetectionSink: Send + Sync {
    /// Hand a single detection to the session sink. Synchronous: the provider's
    /// own task drives detections, and the session's reactor drains this
    /// signal from inside its own poll loop.
    fn emit(&self, detected: DetectedSubtitle);
}
