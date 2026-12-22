//! Non-Windows fallback so the workspace compiles everywhere. Always returns
//! empty results so the cross-platform build stays green.

use gr_core::CaptureTarget;

/// Maximum thumbnail width — mirrors the Windows constant. The fallback
/// implementation never produces an image, but the constant is exported so
/// non-Windows callers can compute matching dimensions for tests.
pub const MAX_THUMB_WIDTH: u32 = 400;

#[derive(Debug)]
pub struct PickerBatchCapture;

impl PickerBatchCapture {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Non-Windows fallback: emit one "unavailable" result per requested
    /// target so the frontend's per-card error handling renders a placeholder
    /// without crashing.
    pub fn run(
        &self,
        targets: &[CaptureTarget],
    ) -> Result<(Vec<PickerThumbnail>, PickerBatchTimings), CaptureBatchError> {
        let results = targets
            .iter()
            .map(|t| PickerThumbnail {
                target: t.clone(),
                jpeg_base64: None,
                error: Some("screen capture is not available on this platform".to_string()),
            })
            .collect();
        let timings = PickerBatchTimings {
            target_count: targets.len(),
            failure_count: targets.len(),
            ..PickerBatchTimings::default()
        };
        Ok((results, timings))
    }
}

impl Default for PickerBatchCapture {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub struct PickerThumbnail {
    pub target: CaptureTarget,
    pub jpeg_base64: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct PickerBatchTimings {
    pub total_ms: f64,
    pub enumerate_ms: f64,
    pub capture_ms: f64,
    /// Mirrors the Windows field name so callers compile on every target.
    pub encode_ms: f64,
    pub target_count: usize,
    pub success_count: usize,
    pub failure_count: usize,
    pub encoded_bytes: usize,
}

/// Non-Windows fallback: encoding is unavailable, so callers get a clear
/// per-call error instead of a fabricated image.
///
/// # Errors
///
/// Always fails on non-Windows targets.
pub fn encode_thumbnail_jpeg(_rgba: &[u8], _width: u32, _height: u32) -> Result<String, String> {
    Err("JPEG thumbnail encoding is only available on Windows".to_owned())
}

#[derive(Debug)]
pub enum CaptureBatchError {}

impl std::fmt::Display for CaptureBatchError {
    fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Ok(())
    }
}

impl std::error::Error for CaptureBatchError {}
