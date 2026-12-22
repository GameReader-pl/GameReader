use std::sync::Arc;

use gr_core::{AppUpdatePhase, AppUpdateStatus, UpdateError, UpdateStatusSink};
use parking_lot::Mutex;

/// The retained status plus its observer.
///
/// Publishing happens under the lock, so the observer sees transitions in the
/// order they were made even when progress arrives from another thread.
pub(crate) struct StatusCell {
    status: Mutex<AppUpdateStatus>,
    sink: Arc<dyn UpdateStatusSink>,
}

impl StatusCell {
    pub(crate) fn new(status: AppUpdateStatus, sink: Arc<dyn UpdateStatusSink>) -> Self {
        Self {
            status: Mutex::new(status),
            sink,
        }
    }

    pub(crate) fn get(&self) -> AppUpdateStatus {
        self.status.lock().clone()
    }

    /// Replaces the step and the last error together.
    pub(crate) fn set(&self, phase: AppUpdatePhase, last_error: Option<UpdateError>) {
        self.update(|status| {
            status.phase = phase;
            status.last_error = last_error;
        });
    }

    /// Applies `change` and publishes the result unless nothing changed.
    pub(crate) fn update(&self, change: impl FnOnce(&mut AppUpdateStatus)) {
        let mut status = self.status.lock();
        let before = status.clone();
        change(&mut status);
        if *status != before {
            self.sink.publish(&status);
        }
    }
}
