//! The session mutex serializes readers. Move the frame out for readback
//! so the free-threaded producer can replace the slot without closing it.

use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

const FRAME_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub(super) struct FrameSlot<T> {
    state: Mutex<State<T>>,
    arrived: Condvar,
    paused: Mutex<bool>,
}

#[derive(Debug)]
struct State<T> {
    latest: Option<(T, Instant)>,
    closed: bool,
}

impl<T> FrameSlot<T> {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                latest: None,
                closed: false,
            }),
            arrived: Condvar::new(),
            paused: Mutex::new(false),
        }
    }

    pub(super) fn receive(&self, fetch: impl FnOnce() -> Option<T>) {
        // Never block a pool callback on Recreate. The resizing thread polls
        // once after reopening the gate to pick up any missed notification.
        let paused = self.paused.lock();
        if *paused {
            return;
        }
        let Some(frame) = fetch() else { return };
        let mut state = self.state.lock();
        if !state.closed {
            let previous = state.latest.replace((frame, Instant::now()));
            self.arrived.notify_one();
            drop(state);
            drop(previous);
        }
    }

    pub(super) fn read<R>(&self, read: impl FnOnce(&T, Instant) -> R) -> Result<R, String> {
        let mut state = self.state.lock();
        self.arrived.wait_while_for(
            &mut state,
            |state| state.latest.is_none() && !state.closed,
            FRAME_TIMEOUT,
        );
        if state.closed {
            return Err("capture target was closed".to_owned());
        }
        let (frame, at) = state
            .latest
            .take()
            .ok_or_else(|| "timed out waiting for a WGC frame".to_owned())?;
        drop(state);

        let result = read(&frame, at);

        // A static target may never deliver another frame. Preserve its
        // original timestamp without overwriting a newer delivery.
        let mut state = self.state.lock();
        if !state.closed && state.latest.is_none() {
            state.latest = Some((frame, at));
        }
        drop(state);
        Ok(result)
    }

    pub(super) fn reset<R>(&self, recreate: impl FnOnce() -> R) -> R {
        // Wait for the previous publication and Close to finish. Release
        // the gate before calling WinRT, which may dispatch another callback.
        *self.paused.lock() = true;
        let previous = self.state.lock().latest.take();
        drop(previous);
        let result = recreate();
        *self.paused.lock() = false;
        result
    }

    pub(super) fn shutdown(&self) {
        // Drain callbacks that were already dispatched before unsubscribe.
        *self.paused.lock() = true;
        self.close();
    }

    pub(super) fn close(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        self.arrived.notify_all();
        let previous = state.latest.take();
        drop(state);
        drop(previous);
    }
}

#[cfg(test)]
mod tests;
