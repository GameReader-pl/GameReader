use std::sync::atomic::{AtomicU64, Ordering};

use gr_core::{AppUpdatePhase, DownloadProgress, UpdateProgress};

use crate::status_cell::StatusCell;

/// Without a known size, publish once per this many bytes.
const UNSIZED_STEP: u64 = 1024 * 1024;
/// No step has been published yet.
const NO_STEP: u64 = u64::MAX;

/// Writes download progress into the status, at most once per whole percent:
/// a download arrives in thousands of chunks and each publish crosses into the
/// webview.
pub(crate) struct ProgressPublisher<'a> {
    status: &'a StatusCell,
    last_step: AtomicU64,
}

impl<'a> ProgressPublisher<'a> {
    pub(crate) fn new(status: &'a StatusCell) -> Self {
        Self {
            status,
            last_step: AtomicU64::new(NO_STEP),
        }
    }
}

impl UpdateProgress for ProgressPublisher<'_> {
    fn report(&self, progress: DownloadProgress) {
        let step = match progress.total {
            Some(total) if total > 0 => progress.downloaded.saturating_mul(100) / total,
            _ => progress.downloaded / UNSIZED_STEP,
        };
        if self.last_step.swap(step, Ordering::Relaxed) == step {
            return;
        }
        self.status.update(|status| {
            // A late report must not pull a finished download back.
            if let AppUpdatePhase::Downloading {
                downloaded, total, ..
            } = &mut status.phase
            {
                *downloaded = progress.downloaded;
                *total = progress.total;
            }
        });
    }
}
