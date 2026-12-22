use std::sync::Arc;

use gr_core::{
    CaptureDeviceInfo, CaptureTarget, CaptureTargetInfo, CaptureThumbnail, MonitorInfo, WindowInfo,
};
use gr_ocr::ScreenCapture;

/// Builds the process-lifetime capture adapter.
///
/// # Errors
///
/// Windows returns the construction failure if the GPU capture engine cannot
/// be initialised. Linux construction cannot fail; it only resolves a live
/// selection when a target is captured.
pub fn screen_capture() -> Result<Arc<dyn ScreenCapture>, String> {
    #[cfg(windows)]
    {
        gr_os_windows::WindowsCapture::new()
            .map(|capture| Arc::new(capture) as Arc<dyn ScreenCapture>)
            .map_err(|error| format!("WindowsCapture::new failed: {error}"))
    }
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::LinuxCapture::new().map(|capture| Arc::new(capture) as Arc<dyn ScreenCapture>)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(Arc::new(gr_ocr::NoopCapture))
    }
}

/// Lists top-level windows that can be captured directly.
///
/// # Errors
///
/// Returns the adapter's enumeration failure.
pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
    #[cfg(windows)]
    {
        gr_os_windows::list_window_infos().map_err(|error| error.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        // The portal owns source enumeration; direct window enumeration is
        // intentionally unavailable and would not be capturable anyway.
        Ok(Vec::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(Vec::new())
    }
}

/// Lists monitors that can be captured directly.
///
/// # Errors
///
/// Returns the adapter's enumeration failure.
pub fn list_monitors() -> Result<Vec<MonitorInfo>, String> {
    #[cfg(windows)]
    {
        gr_os_windows::list_monitor_infos().map_err(|error| error.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        // See `list_windows`: source choice goes through the portal picker.
        Ok(Vec::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(Vec::new())
    }
}

/// Lists video capture devices (capture cards / USB grabbers).
///
/// # Errors
///
/// Returns the adapter's enumeration failure.
pub fn list_capture_devices() -> Result<Vec<CaptureDeviceInfo>, String> {
    #[cfg(windows)]
    {
        gr_os_windows::list_capture_device_infos().map_err(|error| error.to_string())
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

/// Resolves fresh physical-pixel geometry for a target.
///
/// # Errors
///
/// Returns a descriptive failure when the target is not live or the adapter
/// cannot resolve it.
pub fn target_info(target: &CaptureTarget) -> Result<CaptureTargetInfo, String> {
    #[cfg(windows)]
    {
        gr_os_windows::target_info(target).map_err(|error| error.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let capture = gr_os_linux::LinuxCapture::new()?;
        capture
            .target_info(target)
            .map_err(|error| error.to_string())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = target;
        Err("capture targets are not available on this platform".to_owned())
    }
}

/// Resolves the owning process of a window handle, when the platform can.
#[must_use]
pub fn process_id_for_window(hwnd: u64) -> Option<u32> {
    #[cfg(windows)]
    {
        gr_os_windows::process_id_for_window(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// Captures one bounded JPEG thumbnail per target. A failed target carries an
/// error instead of failing the batch.
///
/// # Errors
///
/// Returns only whole-batch failures (e.g. a Windows enumeration error).
pub fn capture_thumbnails(targets: &[CaptureTarget]) -> Result<Vec<CaptureThumbnail>, String> {
    #[cfg(windows)]
    {
        let (results, _timings) = gr_os_windows::PickerBatchCapture::new()
            .run(targets)
            .map_err(|error| error.to_string())?;
        Ok(results
            .into_iter()
            .map(|thumbnail| CaptureThumbnail {
                target: thumbnail.target,
                jpeg_base64: thumbnail.jpeg_base64,
                error: thumbnail.error,
            })
            .collect())
    }
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::capture_thumbnails(targets)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(targets
            .iter()
            .map(|target| CaptureThumbnail {
                target: target.clone(),
                jpeg_base64: None,
                error: Some("capture thumbnails are not available on this platform".to_owned()),
            })
            .collect())
    }
}
