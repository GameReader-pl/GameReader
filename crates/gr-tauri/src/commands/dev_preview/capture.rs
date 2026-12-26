//! Screen capture helpers used by the developer preview. All target routing
//! goes through the platform `ScreenCapture` adapter, so the same functions
//! serve Windows direct targets and the Linux portal target.

use std::sync::{Arc, LazyLock, Mutex};

use gr_core::CaptureTarget;
use gr_ocr::ScreenCapture;

use crate::commands::dev_preview::types::DevError;

/// Process-global capture handle for the dev preview. Continuous preview
/// ticks reuse one adapter instead of rebuilding it every frame.
static CACHED_CAPTURE: LazyLock<Mutex<Option<Arc<dyn ScreenCapture>>>> =
    LazyLock::new(|| Mutex::new(None));

/// Returns the cached platform `ScreenCapture`, building it on first use.
/// A build failure is not cached, so a later call can retry.
pub fn build_capture() -> Result<Arc<dyn ScreenCapture>, DevError> {
    let mut guard = CACHED_CAPTURE.lock().expect("capture cache mutex poisoned");
    if let Some(capture) = guard.as_ref() {
        return Ok(Arc::clone(capture));
    }
    let capture = gr_os::screen_capture().map_err(DevError::CaptureFailed)?;
    *guard = Some(Arc::clone(&capture));
    Ok(capture)
}

/// Captures the primary monitor and encodes it as PNG bytes.
pub fn capture_primary_png() -> Result<Vec<u8>, DevError> {
    capture_for_target(&CaptureTarget::Primary)
}

/// Captures `target` and encodes it as PNG bytes. On Linux the target must be
/// the portal handle returned by `select_portal_capture_target`.
pub fn capture_for_target(target: &CaptureTarget) -> Result<Vec<u8>, DevError> {
    let capture = build_capture()?;
    let info = capture
        .target_info(target)
        .map_err(|error| DevError::CaptureFailed(error.to_string()))?;
    let image = capture
        .capture_full_target(&info)
        .map_err(|error| DevError::CaptureFailed(error.to_string()))?;
    // Authors sample subtitle colours from this picture, so it must show an HDR
    // desktop as an SDR one: those colours go into presets for every player.
    let image = match capture.sdr_colors(&info) {
        Some(colors) => colors.to_sdr(&image),
        None => image,
    };
    super::encoding::encode_png_bytes(&image)
}
