use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{timeout_at, Instant};

use crate::{controller::Inner, Overlay};

const TRACK_INTERVAL: Duration = Duration::from_millis(250);

impl Inner {
    pub(crate) fn start_tracker(&mut self, overlay: Overlay) {
        self.stop_tracker();
        let generation = self.tracker_generation;
        let first_tick = Instant::now() + TRACK_INTERVAL;
        let (stop, receiver) = watch::channel(false);
        self.tracker_stop = Some(stop);
        tokio::spawn(run_tracker(overlay, generation, first_tick, receiver));
    }
}

impl Overlay {
    async fn track_once(&self, generation: u64) -> bool {
        let mut inner = self.0.lock().await;
        if !inner.visible
            || !inner.settings.enabled
            || inner.session_target.is_none()
            || inner.tracker_generation != generation
        {
            return false;
        }

        let frame = match inner.resolve_frame().await {
            Ok(frame) => frame,
            Err(error) => {
                inner.fail_closed(error, "track geometry");
                return false;
            }
        };
        let result = if frame.is_minimized() {
            inner.suspend_for_minimized()
        } else {
            inner.update_frame(frame, false)
        };
        if let Err(error) = result {
            inner.fail_closed(error, "track presenter");
            return false;
        }
        true
    }
}

async fn run_tracker(
    overlay: Overlay,
    generation: u64,
    first_tick: Instant,
    mut stop: watch::Receiver<bool>,
) {
    let mut next_tick = first_tick;
    loop {
        match timeout_at(next_tick, stop.changed()).await {
            Ok(Ok(())) if *stop.borrow() => break,
            Ok(Ok(())) => continue,
            Ok(Err(_)) => break,
            Err(_) => {
                if !overlay.track_once(generation).await {
                    break;
                }
                next_tick = Instant::now() + TRACK_INTERVAL;
            }
        }
    }
}
