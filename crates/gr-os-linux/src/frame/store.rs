//! Latest-frame slot plus format/state notifications for one portal stream.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::format::FrameFormat;

/// One converted frame ready for cropping.
#[derive(Debug, Clone)]
pub(crate) struct Frame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Tightly packed RGBA rows. `Arc<Vec<u8>>` publishes the converter's
    /// allocation without the extra full-frame copy an `Arc<[u8]>` requires.
    pub rgba: Arc<Vec<u8>>,
}

/// Stream state published by the PipeWire thread.
#[derive(Debug, Clone)]
enum StreamState {
    /// Waiting for the first format negotiation.
    Connecting,
    /// At least one frame has been published.
    Streaming,
    /// The stream ended or was revoked.
    Closed(String),
}

#[derive(Debug)]
struct StoreState {
    state: StreamState,
    format: Option<FrameFormat>,
    latest: Option<Frame>,
    /// Previous frame allocation, available for the next conversion when no
    /// reader still holds it. One full-resolution buffer is the whole pool.
    spare: Option<Vec<u8>>,
}

/// Latest-frame slot plus format/state notifications.
///
/// There is exactly one frame slot; publishing replaces the previous frame
/// instead of queueing it. OCR reads the newest picture at its own cadence, so
/// a compositor delivering 60 fps cannot make memory grow with time.
#[derive(Debug)]
pub(crate) struct FrameStore {
    inner: Mutex<StoreState>,
    changed: Condvar,
}

impl FrameStore {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(StoreState {
                state: StreamState::Connecting,
                format: None,
                latest: None,
                spare: None,
            }),
            changed: Condvar::new(),
        })
    }

    /// Publishes the newest frame together with its negotiated format.
    ///
    /// Format and frame are updated under one lock so a reader can never see
    /// a new format with the previous frame's dimensions.
    pub(crate) fn publish_frame(&self, format: FrameFormat, rgba: Vec<u8>) {
        self.publish_inner(Some(format), format.width, format.height, rgba);
    }

    /// Publishes a frame without changing the negotiated format. Test-only:
    /// the real stream always has a format before its first buffer.
    #[cfg(test)]
    pub(crate) fn publish(&self, width: u32, height: u32, rgba: Vec<u8>) {
        self.publish_inner(None, width, height, rgba);
    }

    fn publish_inner(&self, format: Option<FrameFormat>, width: u32, height: u32, rgba: Vec<u8>) {
        let mut state = self.inner.lock();
        if let Some(format) = format {
            if state.format != Some(format) {
                // A format change invalidates the old frame's dimensions.
                recycle_latest(&mut state);
            }
            state.format = Some(format);
        }
        recycle_latest(&mut state);
        state.latest = Some(Frame {
            width,
            height,
            rgba: Arc::new(rgba),
        });
        state.state = StreamState::Streaming;
        self.changed.notify_all();
    }

    /// Takes the recycled full-frame buffer, if the previous frame was no
    /// longer read by anyone. The converter fills it in place; a caller that
    /// gets `None` starts with an empty `Vec`.
    pub(crate) fn take_spare(&self) -> Option<Vec<u8>> {
        self.inner.lock().spare.take()
    }

    /// Marks the stream as unusable. The message is surfaced verbatim so the
    /// portal/revocation reason reaches logs and the UI.
    pub(crate) fn close(&self, reason: impl Into<String>) {
        let mut state = self.inner.lock();
        state.state = StreamState::Closed(reason.into());
        self.changed.notify_all();
    }

    /// Waits up to `timeout` for format negotiation and returns the negotiated
    /// format. Used by the selection command so a portal stream that never
    /// produces frames is an error, not a successful zero-size target.
    pub(crate) fn wait_format(&self, timeout: Duration) -> Result<FrameFormat, String> {
        let deadline = Instant::now() + timeout;
        let mut state = self.inner.lock();
        loop {
            match &state.state {
                StreamState::Closed(reason) => return Err(reason.clone()),
                StreamState::Streaming | StreamState::Connecting => {}
            }
            if let Some(format) = state.format {
                return Ok(format);
            }
            let now = Instant::now();
            if now >= deadline {
                state.state = StreamState::Closed("portal stream produced no format".into());
                return Err("the portal stream produced no format before the timeout".to_owned());
            }
            let wait = deadline.saturating_duration_since(now);
            let _ = self.changed.wait_for(&mut state, wait);
        }
    }

    /// Returns the newest frame, or a descriptive error if the stream is not
    /// running.
    pub(crate) fn latest_frame(&self) -> Result<Frame, String> {
        let state = self.inner.lock();
        match &state.state {
            StreamState::Closed(reason) => Err(reason.clone()),
            StreamState::Connecting => {
                Err("the portal stream has not produced a frame yet".to_owned())
            }
            StreamState::Streaming => state
                .latest
                .clone()
                .ok_or_else(|| "the portal stream has no frame".to_owned()),
        }
    }
}

/// Returns the previous frame's allocation to the spare slot when it is
/// uniquely owned. A reader still holding the frame keeps it; the next
/// conversion then allocates a replacement instead of stealing live bytes.
fn recycle_latest(state: &mut StoreState) {
    let Some(previous) = state.latest.take() else {
        return;
    };
    if state.spare.is_some() {
        return;
    }
    if let Ok(buffer) = Arc::try_unwrap(previous.rgba) {
        state.spare = Some(buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FrameFormat, PixelFormat};
    use super::FrameStore;
    use std::time::Duration;

    fn format(format: PixelFormat, width: u32, height: u32, stride: usize) -> FrameFormat {
        FrameFormat {
            width,
            height,
            stride,
            format,
        }
    }

    #[test]
    fn store_reports_closed_streams_instead_of_a_stale_frame() {
        let store = FrameStore::new();
        store.publish(1, 1, vec![1, 2, 3, 255]);
        assert!(store.latest_frame().is_ok());
        store.close("revoked by the compositor");
        let error = store.latest_frame().unwrap_err();
        assert!(error.contains("revoked"), "{error}");
        assert!(store.wait_format(Duration::from_millis(1)).is_err());
    }

    #[test]
    fn store_keeps_only_the_latest_frame() {
        let store = FrameStore::new();
        store.publish(1, 1, vec![1, 1, 1, 255]);
        store.publish(1, 1, vec![2, 2, 2, 255]);
        let frame = store.latest_frame().unwrap();
        assert_eq!(&*frame.rgba, &[2, 2, 2, 255]);
    }

    #[test]
    fn the_previous_frame_is_recycled_when_no_reader_holds_it() {
        let store = FrameStore::new();
        store.publish(1, 1, vec![1, 1, 1, 255]);
        assert!(
            store.take_spare().is_none(),
            "a live frame must not be taken"
        );
        store.publish(1, 1, vec![2, 2, 2, 255]);
        assert_eq!(store.take_spare().unwrap(), [1, 1, 1, 255]);
        assert!(store.take_spare().is_none(), "only one spare is kept");
    }

    #[test]
    fn a_frame_still_held_by_a_reader_is_not_recycled() {
        let store = FrameStore::new();
        store.publish(1, 1, vec![1, 1, 1, 255]);
        let held = store.latest_frame().unwrap();
        store.publish(1, 1, vec![2, 2, 2, 255]);
        assert!(store.take_spare().is_none());
        assert_eq!(&*held.rgba, &[1, 1, 1, 255]);
    }

    #[test]
    fn publishing_a_frame_also_publishes_its_format() {
        let store = FrameStore::new();
        let negotiated = format(PixelFormat::Rgba, 2, 1, 8);
        store.publish_frame(negotiated, vec![0; 8]);
        assert_eq!(
            store.wait_format(Duration::from_millis(1)).unwrap(),
            negotiated
        );
        assert_eq!(store.latest_frame().unwrap().width, 2);
    }
}
