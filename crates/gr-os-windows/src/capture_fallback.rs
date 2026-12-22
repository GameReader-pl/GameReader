//! Non-Windows fallback so the workspace compiles everywhere. Always returns
//! `OcrError::CaptureUnavailable` so callers don't pull platform deps into
//! non-Windows builds.

use std::fmt;

use gr_core::{CaptureTarget, CaptureTargetInfo, RoiSpec};
use gr_ocr::{OcrError, ScreenCapture};
use image::DynamicImage;

/// Non-Windows stub: no process can be resolved off-platform.
pub fn process_name_for_window(_hwnd: u64) -> Option<String> {
    None
}

/// Non-Windows stub: no process can be resolved off-platform.
pub fn process_id_for_window(_hwnd: u64) -> Option<u32> {
    None
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsCapture;

impl WindowsCapture {
    pub fn new() -> Result<Self, CaptureError> {
        Err(CaptureError::Unavailable)
    }

    pub fn with_monitor_id(_id: u32) -> Result<Self, CaptureError> {
        Err(CaptureError::Unavailable)
    }

    pub fn for_window(_hwnd: u64, _title: String) -> Result<Self, CaptureError> {
        Err(CaptureError::Unavailable)
    }

    pub fn for_target(_target: &gr_core::CaptureTarget) -> Result<Self, CaptureError> {
        Err(CaptureError::Unavailable)
    }

    pub fn capture_full(&self) -> Result<DynamicImage, CaptureError> {
        Err(CaptureError::Unavailable)
    }
}

impl ScreenCapture for WindowsCapture {
    fn target_info(&self, _target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }

    fn capture_full_target(&self, _info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }

    fn capture_target_regions(
        &self,
        _info: &CaptureTargetInfo,
        _specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        Err(OcrError::CaptureUnavailable)
    }
}

/// Non-Windows fallback: returns an empty list.
pub fn list_window_infos() -> Result<Vec<gr_core::WindowInfo>, CaptureError> {
    Ok(Vec::new())
}

/// Non-Windows fallback: returns an empty list.
pub fn list_monitor_infos() -> Result<Vec<gr_core::MonitorInfo>, CaptureError> {
    Ok(Vec::new())
}

/// Non-Windows fallback: returns an empty list.
pub fn list_capture_device_infos() -> Result<Vec<gr_core::CaptureDeviceInfo>, String> {
    Ok(Vec::new())
}

/// Non-Windows fallback: returns a zero-resolved `CaptureTargetInfo`.
pub fn target_info(target: &gr_core::CaptureTarget) -> Result<CaptureTargetInfo, CaptureError> {
    Ok(CaptureTargetInfo {
        target: target.clone(),
        width: 0,
        height: 0,
    })
}

#[derive(Debug)]
pub enum CaptureError {
    Unavailable,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Unavailable => {
                f.write_str("screen capture is not available on this platform")
            }
        }
    }
}

impl std::error::Error for CaptureError {}
