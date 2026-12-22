//! Batched thumbnail capture for the capture-target picker dialog.
//!
//! Strategy differs by target kind:
//!
//! * `Monitor` / `Primary` targets share one capture per distinct monitor
//!   via `GpuCaptureEngine::capture_full(SessionKey::Monitor { id })`.
//! * `Device` targets (capture cards) open the device, take one frame and
//!   close it again unless a running session already holds it.
//! * `Window` targets route by engine tier: WGC uses
//!   `engine.capture_full(SessionKey::Window { hwnd })` (correct for
//!   occluded windows and DX-only games where `PrintWindow` returns
//!   black); the DXGI / GDI tiers fall back to `GdiGrabber::print_window`
//!   because the engine's DXGI / GDI backends translate window ROIs via
//!   monitor capture under the hood, and `print_window` is the cheapest
//!   way to grab that window's own DWM-composited surface.
//!
//! Net cost:
//!
//! 1. One enumeration of `list_monitor_infos` on the calling thread to
//!    resolve `Primary` to a concrete monitor id.
//! 2. One capture per distinct `Monitor` / `Primary` target.
//! 3. Per-target work, split across the file-private `WORKER_COUNT` worker
//!    threads: window targets call the engine (or GDI fallback); all targets
//!    then resize to ≤ [`MAX_THUMB_WIDTH`] px and JPEG-encode.
//!
//! One short lease per engine-routed thumbnail keeps at most one picker-only
//! session resident. A live OCR task sharing that key retains its own lease.

#![allow(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::ops::Deref;
use std::sync::atomic::AtomicUsize;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use fast_image_resize::images::{Image as FastImage, ImageRef};
use fast_image_resize::{PixelType, Resizer};
use gr_core::CaptureTarget;
use image::{GenericImageView, ImageBuffer, Rgba, RgbaImage};
use tracing::{debug, warn};

use crate::engine_global;
use crate::enumeration::list_monitor_infos;
use crate::gpu_capture::{gdi::GdiGrabber, SessionKey, Tier};

/// Maximum thumbnail width in pixels. The picker's aspect-preserving resize
/// caps each thumbnail at this edge while never upscaling.
pub const MAX_THUMB_WIDTH: u32 = 400;

/// JPEG quality (0..=100) used for the picker thumbnails.
const JPEG_QUALITY: u8 = 75;

/// Serialize window capture and encoding to limit picker-only GPU memory
/// to one window's frame pool and staging textures. OCR may independently
/// hold a lease on the same target.
const WORKER_COUNT: usize = 1;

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
    pub encode_ms: f64,
    pub target_count: usize,
    pub success_count: usize,
    pub failure_count: usize,
    pub encoded_bytes: usize,
}

#[derive(Debug)]
pub struct PickerBatchCapture;

impl PickerBatchCapture {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    pub fn run(
        &self,
        targets: &[CaptureTarget],
    ) -> Result<(Vec<PickerThumbnail>, PickerBatchTimings), CaptureBatchError> {
        if targets.is_empty() {
            return Ok((Vec::new(), PickerBatchTimings::default()));
        }
        let total_start = std::time::Instant::now();

        let enum_start = std::time::Instant::now();
        let monitors = list_monitor_infos().map_err(CaptureBatchError::Enumerate)?;
        let plan = build_capture_plan(targets, &monitors);
        let enumerate_ms = enum_start.elapsed().as_secs_f64() * 1_000.0;

        let capture_start = std::time::Instant::now();
        let mut monitor_captures: HashMap<u32, RgbaImage> =
            HashMap::with_capacity(plan.needed_monitor_ids.len());
        for &id in &plan.needed_monitor_ids {
            let key = SessionKey::Monitor { id: Some(id) };
            match capture_full_once(&key) {
                Ok(img) => {
                    monitor_captures.insert(id, img);
                }
                Err(e) => {
                    warn!(monitor_id = id, error = %e, "monitor capture failed");
                }
            }
        }
        let capture_ms = capture_start.elapsed().as_secs_f64() * 1_000.0;

        let encode_start = std::time::Instant::now();
        let results = capture_and_encode_all(targets, &plan, &monitor_captures);
        let encode_ms = encode_start.elapsed().as_secs_f64() * 1_000.0;

        let timings = PickerBatchTimings {
            target_count: results.len(),
            success_count: results.iter().filter(|r| r.jpeg_base64.is_some()).count(),
            failure_count: results
                .iter()
                .filter(|r| r.error.is_some() && r.jpeg_base64.is_none())
                .count(),
            encoded_bytes: results
                .iter()
                .filter_map(|r| r.jpeg_base64.as_ref())
                .map(|s| s.len())
                .sum(),
            enumerate_ms,
            capture_ms,
            encode_ms,
            total_ms: total_start.elapsed().as_secs_f64() * 1_000.0,
        };

        debug!(
            targets = timings.target_count,
            success = timings.success_count,
            failure = timings.failure_count,
            monitors_captured = monitor_captures.len(),
            enumerate_ms = timings.enumerate_ms,
            capture_ms = timings.capture_ms,
            encode_ms = timings.encode_ms,
            total_ms = timings.total_ms,
            encoded_bytes = timings.encoded_bytes,
            "picker thumbnail batch"
        );

        Ok((results, timings))
    }
}

#[derive(Debug, Clone)]
enum TargetPlan {
    WindowCapture { hwnd: u64 },
    DeviceCapture { id: String, name: String },
    MonitorFrame { monitor_id: u32 },
    PrimaryFrame { monitor_id: u32 },
    Unresolved,
}

struct CapturePlan {
    needed_monitor_ids: HashSet<u32>,
    per_target: Vec<TargetPlan>,
}

fn build_capture_plan(targets: &[CaptureTarget], monitors: &[gr_core::MonitorInfo]) -> CapturePlan {
    let primary_monitor_id = monitors
        .iter()
        .find(|m| m.is_primary)
        .map(|m| m.id)
        .or_else(|| monitors.first().map(|m| m.id));

    let mut needed_monitor_ids: HashSet<u32> = HashSet::new();
    let mut per_target: Vec<TargetPlan> = Vec::with_capacity(targets.len());

    for target in targets {
        match target {
            CaptureTarget::Window { hwnd, .. } => {
                per_target.push(TargetPlan::WindowCapture { hwnd: *hwnd });
            }
            CaptureTarget::Monitor { id } => {
                needed_monitor_ids.insert(*id);
                per_target.push(TargetPlan::MonitorFrame { monitor_id: *id });
            }
            CaptureTarget::Primary => {
                if let Some(id) = primary_monitor_id {
                    needed_monitor_ids.insert(id);
                    per_target.push(TargetPlan::PrimaryFrame { monitor_id: id });
                } else {
                    per_target.push(TargetPlan::Unresolved);
                }
            }
            CaptureTarget::Device { id, name } => {
                per_target.push(TargetPlan::DeviceCapture {
                    id: id.clone(),
                    name: name.clone(),
                });
            }
            CaptureTarget::Portal { .. } => per_target.push(TargetPlan::Unresolved),
        }
    }

    CapturePlan {
        needed_monitor_ids,
        per_target,
    }
}

fn encode_rgba_image_as_thumbnail(
    rgba: &ImageBuffer<Rgba<u8>, impl Deref<Target = [u8]>>,
    resizer: &mut Resizer,
) -> Result<String, String> {
    let (src_w, src_h) = rgba.dimensions();
    if src_w == 0 || src_h == 0 {
        return Err(format!("invalid source dimensions {src_w}x{src_h}"));
    }
    let (target_w, target_h) = thumbnail_dimensions(src_w, src_h, MAX_THUMB_WIDTH);
    if target_w == src_w && target_h == src_h {
        encode_rgba_jpeg(rgba)
    } else {
        // Primary and named monitor targets can borrow the same full-resolution frame.
        let src_image = ImageRef::new(src_w, src_h, rgba.as_raw(), PixelType::U8x4)
            .map_err(|e| format!("fast_image_resize src: {e}"))?;
        let mut dst = FastImage::new(target_w, target_h, PixelType::U8x4);
        resizer
            .resize(
                &src_image,
                &mut dst,
                &fast_image_resize::ResizeOptions::default(),
            )
            .map_err(|e| format!("fast_image_resize: {e}"))?;
        let resized_buffer = dst.into_vec();
        let resized = RgbaImage::from_raw(target_w, target_h, resized_buffer).ok_or_else(|| {
            format!("fast_image_resize output is not a valid {target_w}x{target_h} image")
        })?;
        encode_rgba_jpeg(&resized)
    }
}

fn encode_rgba_jpeg(rgba: &impl GenericImageView<Pixel = Rgba<u8>>) -> Result<String, String> {
    let (width, height) = rgba.dimensions();
    let mut buf: Vec<u8> = Vec::with_capacity(((width * height) as usize / 4).max(8 * 1024));
    {
        let mut cursor = Cursor::new(&mut buf);
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, JPEG_QUALITY);
        encoder
            .encode_image(rgba)
            .map_err(|e| format!("jpeg encode: {e}"))?;
    }
    Ok(BASE64.encode(&buf))
}

pub fn encode_thumbnail_jpeg(rgba: &[u8], width: u32, height: u32) -> Result<String, String> {
    if width == 0 || height == 0 {
        return Err(format!("invalid frame dimensions {width}x{height}"));
    }
    if rgba.len() != (width as usize) * (height as usize) * 4 {
        return Err(format!(
            "rgba buffer length {} does not match {width}x{height} (expected {})",
            rgba.len(),
            (width as usize) * (height as usize) * 4
        ));
    }
    let image = ImageBuffer::from_raw(width, height, rgba)
        .ok_or_else(|| format!("rgba buffer is not a valid {width}x{height} image"))?;
    let mut resizer = Resizer::new();
    encode_rgba_image_as_thumbnail(&image, &mut resizer)
}

#[must_use]
pub fn thumbnail_dimensions(src_w: u32, src_h: u32, max_width: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_width == 0 {
        return (1, 1);
    }
    if src_w <= max_width {
        return (src_w, src_h);
    }
    let scale = f64::from(max_width) / f64::from(src_w);
    let new_h = ((f64::from(src_h) * scale).round() as u32).max(1);
    (max_width, new_h)
}

/// Release picker-only resources on both success and failure.
fn capture_full_once(key: &SessionKey) -> Result<RgbaImage, crate::gpu_capture::EngineError> {
    let engine = engine_global();
    let _lease = engine.lease(*key);
    engine.capture_full(key)
}

fn capture_window_thumbnail(hwnd: u64, ctx: &mut WorkerCtx) -> Result<RgbaImage, String> {
    let key = SessionKey::Window { hwnd };
    let tier = engine_global().tier_for(&key);
    if tier == Tier::Wgc {
        capture_full_once(&key).map_err(|e| format!("engine capture_full: {e}"))
    } else {
        let grabber = ctx.gdi.get_or_insert_with(GdiGrabber::new);
        grabber
            .capture_window(hwnd)
            .map_err(|e| format!("print_window: {e}"))
    }
}

fn encode_one(
    original_idx: usize,
    target: CaptureTarget,
    plan: &CapturePlan,
    monitor_captures: &HashMap<u32, RgbaImage>,
    ctx: &mut WorkerCtx,
) -> PickerThumbnail {
    let Some(slot) = plan.per_target.get(original_idx) else {
        return PickerThumbnail {
            target,
            jpeg_base64: None,
            error: Some("internal: plan slot missing".into()),
        };
    };
    let result = match slot {
        TargetPlan::WindowCapture { hwnd } => capture_window_thumbnail(*hwnd, ctx)
            .and_then(|rgba| encode_rgba_image_as_thumbnail(&rgba, &mut ctx.resizer)),
        TargetPlan::DeviceCapture { id, name } => crate::video_device::capture_once(id, name)
            .and_then(|rgba| encode_rgba_image_as_thumbnail(&rgba, &mut ctx.resizer)),
        TargetPlan::MonitorFrame { monitor_id } | TargetPlan::PrimaryFrame { monitor_id } => {
            let monitor_id = *monitor_id;
            monitor_captures
                .get(&monitor_id)
                .ok_or_else(|| format!("monitor {monitor_id} not captured"))
                .and_then(|rgba| encode_rgba_image_as_thumbnail(rgba, &mut ctx.resizer))
        }
        TargetPlan::Unresolved => Err("target unresolved (no primary monitor)".to_string()),
    };
    match result {
        Ok(jpeg_base64) => PickerThumbnail {
            target,
            jpeg_base64: Some(jpeg_base64),
            error: None,
        },
        Err(err) => PickerThumbnail {
            target,
            jpeg_base64: None,
            error: Some(err),
        },
    }
}

struct WorkerCtx {
    resizer: Resizer,
    gdi: Option<GdiGrabber>,
}

impl WorkerCtx {
    fn new() -> Self {
        Self {
            resizer: Resizer::new(),
            gdi: None,
        }
    }
}

fn capture_and_encode_all(
    targets: &[CaptureTarget],
    plan: &CapturePlan,
    monitor_captures: &HashMap<u32, RgbaImage>,
) -> Vec<PickerThumbnail> {
    let n = targets.len();
    let mut results: Vec<Option<PickerThumbnail>> = (0..n).map(|_| None).collect();
    let next_index = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..WORKER_COUNT.min(n))
            .map(|_| {
                let next_index = &next_index;
                scope.spawn(move || {
                    let mut ctx = WorkerCtx::new();
                    let mut out = Vec::new();
                    loop {
                        let i = next_index.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        out.push((
                            i,
                            encode_one(i, targets[i].clone(), plan, monitor_captures, &mut ctx),
                        ));
                    }
                    out
                })
            })
            .collect();

        for handle in handles {
            let worker_results = handle.join().expect("picker worker thread panicked");
            for (i, thumb) in worker_results {
                results[i] = Some(thumb);
            }
        }
    });

    results
        .into_iter()
        .map(|r| r.expect("every target index is filled by exactly one worker"))
        .collect()
}

impl Default for PickerBatchCapture {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub enum CaptureBatchError {
    Enumerate(crate::CaptureError),
}

impl std::fmt::Display for CaptureBatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureBatchError::Enumerate(e) => write!(f, "monitor enumeration failed: {e}"),
        }
    }
}

impl std::error::Error for CaptureBatchError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_landscape_caps_width_and_preserves_aspect() {
        let (w, h) = thumbnail_dimensions(1920, 1080, 320);
        assert_eq!(w, 320);
        assert_eq!(h, 180);
    }

    #[test]
    fn dimensions_portrait_caps_width_and_preserves_aspect() {
        let (w, h) = thumbnail_dimensions(800, 1200, 320);
        assert_eq!(w, 320);
        assert_eq!(h, 480);
    }

    #[test]
    fn dimensions_already_small_is_not_upscaled() {
        let (w, h) = thumbnail_dimensions(200, 150, 320);
        assert_eq!(w, 200);
        assert_eq!(h, 150);
    }

    #[test]
    fn dimensions_exact_cap_returns_same_dimensions() {
        let (w, h) = thumbnail_dimensions(320, 200, 320);
        assert_eq!(w, 320);
        assert_eq!(h, 200);
    }

    #[test]
    fn dimensions_zero_inputs_fall_back_to_1x1() {
        assert_eq!(thumbnail_dimensions(0, 100, 320), (1, 1));
        assert_eq!(thumbnail_dimensions(100, 0, 320), (1, 1));
        assert_eq!(thumbnail_dimensions(100, 100, 0), (1, 1));
    }

    #[test]
    fn jpeg_round_trip_decodes_with_jpeg_magic_and_expected_size() {
        let img = RgbaImage::from_fn(1280, 720, |x, y| {
            Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        });
        let b64 = encode_thumbnail_jpeg(img.as_raw(), 1280, 720).expect("encode ok");
        let bytes = BASE64.decode(&b64).expect("decode ok");
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        assert_eq!(&bytes[bytes.len() - 2..], &[0xFF, 0xD9]);
        let decoded = image::load_from_memory(&bytes).expect("jpeg decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 225));
    }

    #[test]
    fn jpeg_skips_resize_when_already_small() {
        let img = RgbaImage::from_fn(200, 100, |_, _| Rgba([40, 80, 120, 255]));
        let b64 = encode_thumbnail_jpeg(img.as_raw(), 200, 100).expect("encode ok");
        let decoded = image::load_from_memory(&BASE64.decode(&b64).unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (200, 100));
    }

    #[test]
    fn primary_and_named_monitor_share_the_same_thumbnail_source() {
        let image = RgbaImage::from_fn(800, 450, |x, y| Rgba([x as u8, y as u8, 128, 255]));
        let expected = encode_thumbnail_jpeg(image.as_raw(), 800, 450).unwrap();
        let frames = HashMap::from([(7, image)]);
        let targets = [CaptureTarget::Primary, CaptureTarget::Monitor { id: 7 }];
        let plan = CapturePlan {
            needed_monitor_ids: HashSet::from([7]),
            per_target: vec![
                TargetPlan::PrimaryFrame { monitor_id: 7 },
                TargetPlan::MonitorFrame { monitor_id: 7 },
            ],
        };
        let results = capture_and_encode_all(&targets, &plan, &frames);
        assert_eq!(results.len(), targets.len());
        for (result, target) in results.iter().zip(targets) {
            assert_eq!(result.target, target);
            assert_eq!(result.jpeg_base64.as_ref(), Some(&expected));
        }
    }

    #[test]
    fn jpeg_rejects_zero_dimensions() {
        let err = encode_thumbnail_jpeg(&[], 0, 0).unwrap_err();
        assert!(err.contains("invalid frame dimensions"));
    }

    #[test]
    fn jpeg_rejects_buffer_length_mismatch() {
        let err = encode_thumbnail_jpeg(&[0; 8], 100, 100).unwrap_err();
        assert!(err.contains("does not match"));
    }
}
