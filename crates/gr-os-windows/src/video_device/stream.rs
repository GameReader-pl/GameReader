//! One open capture device: a dedicated thread pulls frames from the Media
//! Foundation reader as fast as the device delivers them and keeps only the
//! latest, so a capture always reads the current picture instead of draining
//! a queue of stale ones.

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use tracing::{debug, info, warn};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaSource, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR,
};

use super::frame::RawFrame;
use super::media::{self, Access, MfRuntime, OpenedDevice, StreamLayout, VIDEO_STREAM};

/// Opening a capture card and negotiating its first frame routinely takes a
/// second or two; some drivers need longer after the HDMI source wakes.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// Upper bound on Media Foundation opening the device. A driver that never
/// answers must not hold the registry lock (and with it every capture, the
/// session start and the stop button behind it) forever.
const OPEN_TIMEOUT: Duration = Duration::from_secs(8);

/// How long `Drop` waits for the reader thread to release the device before
/// leaving it to finish on its own.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// A failed stream is reported as-is for this long before the device is
/// reopened, so a busy card (e.g. held exclusively by OBS) costs one open
/// attempt per interval instead of one per OCR tick.
const RETRY_AFTER: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Latest {
    frame: Option<RawFrame>,
    /// Why the reader thread stopped, once it has, and when.
    failure: Option<(String, Instant)>,
    /// The reader thread has released the device and exited.
    finished: bool,
}

struct Shared {
    latest: Mutex<Latest>,
    changed: Condvar,
    stop: AtomicBool,
    /// The live media source. The reader thread replaces it when it falls back
    /// from shared to exclusive access; `Drop` takes it to unblock the reader.
    source: Mutex<Option<SourceHandle>>,
}

/// The media source, handed to the owner so `Drop` can shut it down.
///
/// SAFETY: Media Foundation media sources are free-threaded — `Shutdown` may
/// be called from any thread, and is the documented way to unblock a
/// synchronous `ReadSample` waiting on another one.
struct SourceHandle(IMFMediaSource);
unsafe impl Send for SourceHandle {}
unsafe impl Sync for SourceHandle {}

pub(crate) struct DeviceStream {
    name: String,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    pub(crate) last_used: Mutex<Instant>,
}

impl DeviceStream {
    /// Opens the device on a new reader thread and returns once the device is
    /// streaming (or failed to open).
    pub(crate) fn open(id: &str, name: &str) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            latest: Mutex::new(Latest::default()),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            source: Mutex::new(None),
        });
        let (opened_tx, opened_rx) = std::sync::mpsc::sync_channel(1);
        let thread_shared = Arc::clone(&shared);
        let thread_id = id.to_owned();
        let thread = std::thread::Builder::new()
            .name("gr-video-device".to_owned())
            .spawn(move || {
                run_reader(&thread_id, &thread_shared, &opened_tx);
                thread_shared.latest.lock().finished = true;
                thread_shared.changed.notify_all();
            })
            .map_err(|error| format!("failed to start the video device thread: {error}"))?;

        match opened_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok((layout, access))) => {
                info!(
                    device = name,
                    width = layout.width,
                    height = layout.height,
                    format = ?layout.format,
                    access = ?access,
                    "video capture device opened"
                );
                Ok(Self {
                    name: name.to_owned(),
                    shared,
                    thread: Some(thread),
                    last_used: Mutex::new(Instant::now()),
                })
            }
            Ok(Err(message)) => {
                let _ = thread.join();
                Err(message)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Leave the thread behind: it shuts down whatever it opens as
                // soon as it sees `stop` (see `publish_source`).
                request_stop(&shared);
                warn!(device = name, "video capture device did not open in time");
                Err(format!(
                    "\"{name}\" did not respond — reconnect the device or restart the                      application that uses it"
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
                Err("the video device thread exited before opening the device".to_owned())
            }
        }
    }

    /// Runs `read` against the latest frame, waiting for the first one after
    /// opening.
    pub(crate) fn with_latest<T>(&self, read: impl FnOnce(&RawFrame) -> T) -> Result<T, String> {
        *self.last_used.lock() = Instant::now();
        let deadline = Instant::now() + FIRST_FRAME_TIMEOUT;
        let mut latest = self.shared.latest.lock();
        loop {
            if let Some(frame) = latest.frame.as_ref() {
                return Ok(read(frame));
            }
            if let Some((failure, _)) = latest.failure.as_ref() {
                return Err(failure.clone());
            }
            if self
                .shared
                .changed
                .wait_until(&mut latest, deadline)
                .timed_out()
            {
                return Err(format!(
                    "no picture from \"{}\" — check that the source device is on and sending video",
                    self.name
                ));
            }
        }
    }

    /// Whether the reader thread has stopped (device unplugged, stream error).
    pub(crate) fn has_failed(&self) -> bool {
        self.shared.latest.lock().failure.is_some()
    }

    /// Whether the stream failed too recently to be worth reopening yet.
    pub(crate) fn failed_recently(&self) -> bool {
        self.shared
            .latest
            .lock()
            .failure
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() < RETRY_AFTER)
    }
}

fn request_stop(shared: &Shared) {
    shared.stop.store(true, Ordering::Release);
    if let Some(SourceHandle(source)) = shared.source.lock().take() {
        unsafe {
            let _ = source.Shutdown();
        }
    }
}

impl Drop for DeviceStream {
    fn drop(&mut self) {
        request_stop(&self.shared);
        // Joining unconditionally would hang whoever drops the stream (the
        // registry, under its lock) if a driver ignores the shutdown.
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        let mut latest = self.shared.latest.lock();
        while !latest.finished {
            if self
                .shared
                .changed
                .wait_until(&mut latest, deadline)
                .timed_out()
            {
                warn!(device = %self.name, "video capture device did not close in time");
                return;
            }
        }
        drop(latest);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        debug!(device = %self.name, "video capture device closed");
    }
}

type Opened = Result<(StreamLayout, Access), String>;

fn run_reader(id: &str, shared: &Shared, opened: &std::sync::mpsc::SyncSender<Opened>) {
    let runtime = match MfRuntime::start() {
        Ok(runtime) => runtime,
        Err(message) => {
            let _ = opened.send(Err(message));
            return;
        }
    };
    let mut device = match open_preferring_shared(id) {
        Ok(device) => device,
        Err(message) => {
            let _ = opened.send(Err(message));
            return;
        }
    };
    publish_source(shared, &device);
    let _ = opened.send(Ok((device.layout, device.access)));

    let failure = loop {
        let end = pump_frames(&device.reader, device.layout, shared);
        shutdown(&device);
        let retry_exclusively = device.access == Access::Shared
            && !end.received_frame
            && !shared.stop.load(Ordering::Acquire);
        if !retry_exclusively {
            break end.reason;
        }
        // Shared access needs Windows 11 24H2+ and a driver behind Frame
        // Server; without either the shared stream dies before its first
        // frame, while exclusive access still works when nobody else holds
        // the device.
        info!(error = %end.reason, "shared video device access failed; retrying exclusively");
        match media::open_device(id, Access::Controlling) {
            Ok(exclusive) => {
                device = exclusive;
                publish_source(shared, &device);
            }
            Err(message) => break message,
        }
    };
    if !shared.stop.load(Ordering::Acquire) {
        warn!(error = %failure, "video capture device stream stopped");
    }
    shared.latest.lock().failure = Some((failure, Instant::now()));
    shared.changed.notify_all();
    drop(device);
    drop(runtime);
}

/// Shared access first, so a capture card already used by OBS (or opened by
/// OBS later) keeps working in both; exclusive access when sharing is refused.
fn open_preferring_shared(id: &str) -> Result<OpenedDevice, String> {
    media::open_device(id, Access::Shared).or_else(|shared_error| {
        debug!(error = %shared_error, "shared video device open failed; opening exclusively");
        media::open_device(id, Access::Controlling)
    })
}

/// Hands the live source to the owner. When the owner is already dropping the
/// stream, shuts it down at once so the reader cannot block on it.
fn publish_source(shared: &Shared, device: &OpenedDevice) {
    let mut source = shared.source.lock();
    if shared.stop.load(Ordering::Acquire) {
        shutdown(device);
    } else {
        *source = Some(SourceHandle(device.source.clone()));
    }
}

fn shutdown(device: &OpenedDevice) {
    unsafe {
        let _ = device.source.Shutdown();
    }
}

struct PumpEnd {
    reason: String,
    received_frame: bool,
}

/// Reads until stopped or the stream fails; returns why it ended.
fn pump_frames(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    mut layout: StreamLayout,
    shared: &Shared,
) -> PumpEnd {
    let mut spare = Vec::new();
    let mut received_frame = false;
    let end = |reason: String, received_frame: bool| PumpEnd {
        reason,
        received_frame,
    };
    while !shared.stop.load(Ordering::Acquire) {
        let mut flags = 0u32;
        let mut sample = None;
        let read = unsafe {
            reader.ReadSample(
                VIDEO_STREAM,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        };
        if let Err(error) = read {
            return end(
                media::describe("reading from the video device", &error),
                received_frame,
            );
        }
        let flags = flags as i32;
        if flags & MF_SOURCE_READERF_ERROR.0 != 0 {
            return end(
                "the video device reported a stream error".to_owned(),
                received_frame,
            );
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 != 0 {
            return end(
                "the video device stopped streaming".to_owned(),
                received_frame,
            );
        }
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 != 0 {
            match media::current_layout(reader) {
                Ok(changed) => {
                    info!(
                        width = changed.width,
                        height = changed.height,
                        "video device mode changed"
                    );
                    layout = changed;
                }
                Err(message) => return end(message, received_frame),
            }
        }
        let Some(sample) = sample else { continue };
        if let Err(message) = media::copy_sample(&sample, &layout, &mut spare) {
            // A single malformed sample is not worth tearing the stream down.
            debug!(error = %message, "skipped a video device frame");
            continue;
        }
        let mut latest = shared.latest.lock();
        let recycled = latest.frame.take().map(|frame| frame.data);
        latest.frame = Some(RawFrame {
            format: layout.format,
            matrix: layout.matrix,
            width: layout.width,
            height: layout.height,
            data: std::mem::replace(&mut spare, recycled.unwrap_or_default()),
        });
        drop(latest);
        shared.changed.notify_all();
        received_frame = true;
    }
    end("stopped".to_owned(), received_frame)
}
