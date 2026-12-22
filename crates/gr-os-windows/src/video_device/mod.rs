//! Video capture devices (HDMI capture cards, USB grabbers) as capture
//! targets, read through Media Foundation.
//!
//! Each device in use is held open by one [`DeviceStream`] in a process-wide
//! registry, so the OCR loop's per-tick captures reuse the stream instead of
//! reopening the device (which takes seconds). A reaper thread closes a stream
//! once nothing has read from it for [`IDLE_TTL`]: the capture port has no
//! "session ended" hook, and an open stream keeps the device busy for every
//! other application.

mod format_choice;
mod frame;
mod media;
mod stream;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gr_core::{CaptureDeviceInfo, RoiSpec};
use image::RgbaImage;
use parking_lot::Mutex;

use stream::DeviceStream;

/// How long an unread device stays open. Well above the OCR capture interval,
/// well below "the user notices their capture card is still busy".
const IDLE_TTL: Duration = Duration::from_secs(10);
const REAP_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Registry {
    streams: Mutex<HashMap<String, Arc<DeviceStream>>>,
    reaper_running: AtomicBool,
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

/// Every video capture device Windows reports.
pub fn list_capture_device_infos() -> Result<Vec<CaptureDeviceInfo>, String> {
    let _runtime = media::MfRuntime::start()?;
    let devices = media::list_devices()?;
    tracing::debug!(count = devices.len(), "list_capture_device_infos");
    Ok(devices)
}

/// Current frame size of the device, opening it if needed.
pub(crate) fn frame_dims(id: &str, name: &str) -> Result<(u32, u32), String> {
    stream(id, name)?.with_latest(|frame| (frame.width, frame.height))
}

/// The latest full frame as RGBA.
pub(crate) fn capture_full(id: &str, name: &str) -> Result<RgbaImage, String> {
    stream(id, name)?.with_latest(frame::RawFrame::to_rgba)
}

/// Each ROI of the latest frame, projected onto that frame's own size.
pub(crate) fn capture_regions(
    id: &str,
    name: &str,
    specs: &[RoiSpec],
) -> Result<Vec<RgbaImage>, String> {
    stream(id, name)?.with_latest(|frame| {
        specs
            .iter()
            .map(|spec| frame.region_to_rgba(spec.to_pixels(frame.width, frame.height)))
            .collect()
    })
}

/// One frame for a picker thumbnail. Closes the device again unless something
/// else (a running session) already had it open.
pub(crate) fn capture_once(id: &str, name: &str) -> Result<RgbaImage, String> {
    let was_open = registry().streams.lock().contains_key(id);
    let frame = capture_full(id, name);
    if !was_open {
        let closed = registry().streams.lock().remove(id);
        drop(closed);
    }
    frame
}

fn stream(id: &str, name: &str) -> Result<Arc<DeviceStream>, String> {
    let registry = registry();
    // Held while opening so two callers cannot open the same device twice;
    // the second would fail with "in use" against our own first stream.
    let mut streams = registry.streams.lock();
    if let Some(open) = streams.get(id) {
        if !open.has_failed() || open.failed_recently() {
            return Ok(Arc::clone(open));
        }
        // Unplugged or errored: reopen, which also reports a still-missing
        // device with a fresh error instead of the stale one.
        streams.remove(id);
    }
    let opened = Arc::new(DeviceStream::open(id, name)?);
    streams.insert(id.to_owned(), Arc::clone(&opened));
    drop(streams);
    ensure_reaper(registry);
    Ok(opened)
}

fn ensure_reaper(registry: &'static Registry) {
    if registry.reaper_running.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("gr-video-device-reaper".to_owned())
        .spawn(move || loop {
            std::thread::sleep(REAP_INTERVAL);
            let mut streams = registry.streams.lock();
            let now = Instant::now();
            let idle: Vec<String> = streams
                .iter()
                .filter(|(_, stream)| {
                    Arc::strong_count(stream) == 1
                        && now.duration_since(*stream.last_used.lock()) >= IDLE_TTL
                })
                .map(|(id, _)| id.clone())
                .collect();
            let closed: Vec<_> = idle.iter().filter_map(|id| streams.remove(id)).collect();
            let empty = streams.is_empty();
            if empty {
                registry.reaper_running.store(false, Ordering::Release);
            }
            drop(streams);
            // Dropping joins each reader thread; do it outside the lock.
            drop(closed);
            if empty {
                return;
            }
        });
    if spawned.is_err() {
        registry.reaper_running.store(false, Ordering::Release);
    }
}
