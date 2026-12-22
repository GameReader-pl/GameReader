//! Batched picker-thumbnail command. One Tauri call per refresh — replaces the
//! previous per-card `devCaptureFrameFor` loop in the capture-target picker
//! dialog. The blocking OS-side batch runs inside `spawn_blocking` so the
//! runtime worker is never held by enumeration / capture / JPEG encode.

use gr_core::CaptureTarget;
use serde::Serialize;
use specta::Type;

#[derive(Debug, Serialize, Type)]
pub struct CaptureTargetThumbnailsResult {
    pub results: Vec<CaptureTargetThumbnail>,
}

#[derive(Debug, Serialize, Type)]
pub struct CaptureTargetThumbnail {
    pub target: CaptureTarget,
    /// Pre-built `data:image/jpeg;base64,…` URL ready to assign to an
    /// `<img src>`. `None` when capture failed for this target.
    pub data_url: Option<String>,
    pub error: Option<String>,
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(targets), err)]
pub async fn capture_target_thumbnails(
    targets: Vec<CaptureTarget>,
) -> Result<CaptureTargetThumbnailsResult, String> {
    let count = targets.len();
    crate::mem_diag::log_memory("capture_target_thumbnails:begin");
    let results = tokio::task::spawn_blocking(move || gr_os::capture_thumbnails(&targets))
        .await
        .map_err(|e| format!("capture_target_thumbnails: blocking join failed: {e}"))??;

    tracing::debug!(
        targets = count,
        successes = results.iter().filter(|r| r.jpeg_base64.is_some()).count(),
        "capture_target_thumbnails: batch complete"
    );

    // The batch's monitor + per-window RGBA capture buffers (native
    // resolution before downscaling — a single 1920x1080 monitor capture is
    // ~8 MB raw, a maximized window comparably large) are all dropped by
    // the time `run` returns, but mimalloc doesn't hand freed pages back to
    // the OS immediately; its background purge lags behind, so RSS sits at
    // whatever high-water mark this batch reached until something forces
    // the reclaim. Do that now — same rationale as `stop_session`'s
    // `mi_collect(true)` for the OCR engines' arenas — so a picker refresh
    // doesn't leave a lingering spike behind after its buffers are gone.
    #[allow(unsafe_code)]
    unsafe {
        libmimalloc_sys::mi_collect(true)
    };
    crate::mem_diag::log_memory("capture_target_thumbnails:after_reclaim");

    Ok(CaptureTargetThumbnailsResult {
        results: results
            .into_iter()
            .map(|r| CaptureTargetThumbnail {
                target: r.target,
                data_url: r
                    .jpeg_base64
                    .map(|b64| format!("data:image/jpeg;base64,{b64}")),
                error: r.error,
            })
            .collect(),
    })
}
