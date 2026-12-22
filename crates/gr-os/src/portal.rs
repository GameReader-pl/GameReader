use gr_core::CaptureTarget;

/// Opens the system ScreenCast picker and keeps the authorized source alive.
///
/// The returned [`CaptureTarget::Portal`] is opaque. Pass it to
/// `start_session`/`get_capture_target_info` unchanged; selecting again closes
/// the previous source first.
///
/// # Errors
///
/// Returns a descriptive error when the portal is unavailable, the user
/// cancels, the stream never negotiates a format, or the platform has no
/// portal implementation.
pub async fn select_portal_capture_target() -> Result<CaptureTarget, String> {
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::select_portal_target().await
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("portal screen capture is only available on Linux".to_owned())
    }
}

/// Releases a portal source by its opaque handle.
///
/// # Errors
///
/// Rejects a handle that is not the active selection; closing an already
/// closed selection is a no-op.
pub async fn close_portal_capture_target(id: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::close_portal_target(id).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = id;
        Ok(())
    }
}

/// Releases the exact portal handle a native session consumed.
///
/// Unlike [`close_portal_capture_target`], a handle that a newer selection has
/// already replaced is not an error: the newer selection is left untouched and
/// `false` is returned. `true` means this call took the live selection and
/// closed it. An error means the handle left the registry but the compositor's
/// bounded D-Bus close failed; the handle is consumed either way.
///
/// # Errors
///
/// Returns a descriptive error for a failed compositor close. The caller must
/// still treat the handle as consumed.
pub async fn release_portal_capture_target(id: &str) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        gr_os_linux::release_portal_target(id).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = id;
        Ok(false)
    }
}
