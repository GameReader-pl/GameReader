//! Windows-specific screen capture. Thin facade over the
//! `gpu_capture::GpuCaptureEngine` global singleton. Direct full-frame methods
//! use the constructor key; `ScreenCapture` methods derive their key from each
//! call's `CaptureTargetInfo` so one shared handle can route every target.
//!
//! Monitor targets go through `SessionKey::Monitor { id }`; window targets
//! go through `SessionKey::Window { hwnd }` and the engine picks WGC (when
//! available) vs DXGI / GDI monitor translation internally. The handle is
//! `Send + Sync` because every field is `Send + Sync` — no
//! `unsafe impl Send + Sync` is needed.

#![allow(unsafe_code)]

use std::fmt;
use std::sync::Arc;

use gr_core::{CaptureTarget, CaptureTargetInfo, RoiSpec};
use gr_ocr::{OcrError, ScreenCapture, SdrColors};
use image::{DynamicImage, RgbaImage};
use parking_lot::Mutex;

use crate::engine_global;
use crate::engine_window_dims;
use crate::gpu_capture::{EngineError, ResolvedTarget, RoiBatch, SessionKey, SessionLease, Tier};

/// The full monitor (or window surface) capture target. Wraps a precomputed
/// `SessionKey` so per-call methods don't re-resolve the target.
pub struct WindowsCapture {
    key: SessionKey,
    // Only the task-scoped handle owns a lease. Preview handles use idle expiry.
    active: Option<Mutex<Option<SessionLease>>>,
}

impl fmt::Debug for WindowsCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsCapture")
            .field("tier", &self.tier())
            .finish_non_exhaustive()
    }
}

impl WindowsCapture {
    /// Resolves the primary monitor once. Returns `CaptureError::NoMonitor`
    /// when no display is attached.
    pub fn new() -> Result<Self, CaptureError> {
        Self::for_target(&CaptureTarget::Primary)
    }

    /// Resolves a specific monitor by OS id.
    pub fn with_monitor_id(id: u32) -> Result<Self, CaptureError> {
        Self::for_target(&CaptureTarget::Monitor { id })
    }

    pub fn for_window(hwnd: u64, _title: String) -> Result<Self, CaptureError> {
        Self::for_window_with_title(hwnd)
    }

    pub fn for_target(target: &CaptureTarget) -> Result<Self, CaptureError> {
        match target {
            CaptureTarget::Primary => Self::for_primary(),
            CaptureTarget::Monitor { id } => Self::for_monitor_id(*id),
            CaptureTarget::Window { hwnd, .. } => Self::for_window_with_title(*hwnd),
            CaptureTarget::Device { name, .. } => Err(CaptureError::Os(format!(
                "capture device \"{name}\" has no engine session; capture it through ScreenCapture"
            ))),
            CaptureTarget::Portal { .. } => Err(CaptureError::Os(
                "portal capture targets are Linux-only".to_owned(),
            )),
        }
    }

    fn for_primary() -> Result<Self, CaptureError> {
        crate::resolve_monitor(None).map_err(CaptureError::Os)?;
        Ok(Self {
            key: SessionKey::Monitor { id: None },
            active: None,
        })
    }

    fn for_monitor_id(id: u32) -> Result<Self, CaptureError> {
        crate::resolve_monitor(Some(id)).map_err(|_| CaptureError::MonitorNotFound { id })?;
        Ok(Self {
            key: SessionKey::Monitor { id: Some(id) },
            active: None,
        })
    }

    fn for_window_with_title(hwnd: u64) -> Result<Self, CaptureError> {
        engine_window_dims(hwnd)
            .ok_or_else(|| CaptureError::Os("capture window is no longer available".to_owned()))?;
        Ok(Self {
            key: SessionKey::Window { hwnd },
            active: None,
        })
    }

    fn follow_target(&self, route: &Route<'_>) {
        let Some(active) = &self.active else { return };
        let next = match route {
            Route::Engine(key) => Some(*key),
            _ => None,
        };
        let mut current = active.lock();
        if current.as_ref().map(|lease| lease.key) != next {
            *current = next.map(|key| engine_global().lease(key));
        }
    }

    /// Tier the engine would currently use for this target (WGC → DXGI → GDI).
    /// Used by the picker to decide between `engine.capture_full` and the GDI
    /// `print_window` fallback for window thumbnails.
    #[must_use]
    pub fn tier(&self) -> Tier {
        engine_global().tier_for(&self.key)
    }

    /// Captures the entire monitor (or window) as an RGBA8 image. Used by the
    /// dev-preview canvas, which wants the full surface rather than a per-ROI
    /// region.
    pub fn capture_full(&self) -> Result<DynamicImage, CaptureError> {
        let img = engine_global()
            .capture_full(&self.key)
            .map_err(map_engine_error)?;
        Ok(DynamicImage::ImageRgba8(img))
    }
}

fn map_engine_error(error: EngineError) -> CaptureError {
    match error {
        EngineError::TargetGone { message } => CaptureError::Os(message),
        other => CaptureError::Os(other.to_string()),
    }
}

fn map_rois(specs: &[RoiSpec], width: u32, height: u32) -> Result<RoiBatch<'static>, OcrError> {
    let rois = RoiBatch::map(specs, |spec| spec.to_pixels(width, height));
    if let Some(pixels) = rois
        .as_slice()
        .iter()
        .find(|r| r.width == 0 || r.height == 0)
    {
        return Err(OcrError::CaptureFailed(format!(
            "capture ROI scaled to zero extent ({}x{})",
            pixels.width, pixels.height
        )));
    }
    Ok(rois)
}

impl ScreenCapture for WindowsCapture {
    fn session_capture(&self) -> Option<Arc<dyn ScreenCapture>> {
        Some(Arc::new(Self {
            key: self.key,
            active: Some(Mutex::new(None)),
        }))
    }

    fn target_info(&self, target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        crate::enumeration::target_info(target)
            .map_err(|error| OcrError::CaptureFailed(error.to_string()))
    }

    fn capture_full_target(&self, info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        let img: RgbaImage = match route(&info.target) {
            Route::Engine(key) => engine_global()
                .capture_full(&key)
                .map_err(|error| OcrError::CaptureFailed(error.to_string()))?,
            Route::Device { id, name } => {
                crate::video_device::capture_full(id, name).map_err(OcrError::CaptureFailed)?
            }
            Route::Unsupported(message) => return Err(OcrError::CaptureFailed(message.to_owned())),
        };
        Ok(DynamicImage::ImageRgba8(img))
    }

    fn capture_target_regions(
        &self,
        info: &CaptureTargetInfo,
        specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        if specs.is_empty() {
            return Ok(Vec::new());
        }
        let route = route(&info.target);
        self.follow_target(&route);
        let key = match route {
            Route::Engine(key) => key,
            Route::Device { id, name } => {
                // Projected onto the device frame's own size inside the
                // registry: a source switching resolution mid-session must
                // not be read with stale dimensions.
                let images = crate::video_device::capture_regions(id, name, specs)
                    .map_err(OcrError::CaptureFailed)?;
                return Ok(images.into_iter().map(DynamicImage::ImageRgba8).collect());
            }
            Route::Unsupported(message) => {
                return Err(OcrError::CaptureFailed(message.to_owned()));
            }
        };
        let target = ResolvedTarget::resolve(key)
            .map_err(|error| OcrError::CaptureFailed(error.to_string()))?;
        let (width, height) = target.dims();
        let rois = map_rois(specs, width, height)?;
        let images = engine_global()
            .capture_resolved_rois(target, rois.as_slice())
            .map_err(|error| OcrError::CaptureFailed(error.to_string()))?;
        Ok(images.into_iter().map(DynamicImage::ImageRgba8).collect())
    }

    fn sdr_colors(&self, info: &CaptureTargetInfo) -> Option<SdrColors> {
        match route(&info.target) {
            Route::Engine(key) => engine_global().sdr_colors(&key),
            Route::Device { .. } | Route::Unsupported(_) => None,
        }
    }

    fn log_session_diagnostics(&self, info: &CaptureTargetInfo) {
        crate::process_power::log_process_power_state();
        if let Route::Engine(key) = route(&info.target) {
            crate::gpu_capture::log_session_gpu_diagnostics(engine_global(), key);
            crate::gpu_capture::log_target_window(key);
        }
    }
}

/// Where a target's frames come from: the GPU screen-capture engine, or a
/// video capture device stream.
enum Route<'a> {
    Engine(SessionKey),
    Device { id: &'a str, name: &'a str },
    Unsupported(&'static str),
}

fn route(target: &CaptureTarget) -> Route<'_> {
    match target {
        CaptureTarget::Primary => Route::Engine(SessionKey::Monitor { id: None }),
        CaptureTarget::Monitor { id } => Route::Engine(SessionKey::Monitor { id: Some(*id) }),
        CaptureTarget::Window { hwnd, .. } => Route::Engine(SessionKey::Window { hwnd: *hwnd }),
        CaptureTarget::Device { id, name } => Route::Device { id, name },
        CaptureTarget::Portal { .. } => Route::Unsupported("portal capture targets are Linux-only"),
    }
}

#[derive(Debug)]
pub enum CaptureError {
    Os(String),
    NoMonitor,
    MonitorNotFound { id: u32 },
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Os(message) => write!(f, "{message}"),
            CaptureError::NoMonitor => f.write_str("no monitor detected"),
            CaptureError::MonitorNotFound { id } => write!(f, "monitor id {id} not found"),
        }
    }
}

impl std::error::Error for CaptureError {}

pub use crate::enumeration::{list_monitor_infos, list_window_infos, target_info};

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{PixelRect, ReferenceFrame, RoiAnchor, RoiGeometry, RoiRect};

    fn stretch_spec(rect: RoiRect) -> RoiSpec {
        RoiSpec {
            rect,
            geometry: RoiGeometry::Stretch,
        }
    }

    #[test]
    fn map_rois_scales_to_target_dimensions() {
        let specs = [stretch_spec(RoiRect {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.25,
        })];
        let result = map_rois(&specs, 200, 100).expect("valid scaling");
        let result = result.as_slice();
        assert_eq!(result[0].x, 0);
        assert_eq!(result[0].y, 0);
        assert_eq!(result[0].width, 100);
        assert_eq!(result[0].height, 25);
    }

    #[test]
    fn map_rois_anchored_cross_aspect() {
        let specs = [RoiSpec {
            rect: RoiRect {
                x: 0.25,
                y: 0.85,
                width: 0.5,
                height: 0.1,
            },
            geometry: RoiGeometry::Anchored {
                reference: ReferenceFrame {
                    width: 1920,
                    height: 1080,
                },
                anchor: Some(RoiAnchor::BottomCenter),
                ui_scale: None,
            },
        }];
        assert_eq!(
            map_rois(&specs, 3440, 1440).unwrap().as_slice()[0],
            PixelRect {
                x: 1080,
                y: 1224,
                width: 1280,
                height: 144,
            }
        );
    }

    #[test]
    fn live_window_dimensions_keep_the_one_pixel_floor() {
        let target = ResolvedTarget::Window {
            hwnd: 1,
            rect: windows::Win32::Foundation::RECT::default(),
        };
        assert_eq!(target.dims(), (1, 1));
    }
}
