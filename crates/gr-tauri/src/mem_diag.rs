//! Process-memory diagnostics.
//!
//! During an OCR session the resident set is dominated by a few big consumers —
//! the MNN det/rec session arenas (the weights are only ~15 MB; the arenas grow
//! to the largest input shape seen, can reach hundreds of MB, and are released
//! only when the engines are dropped), the loaded voice-pack subtitle index,
//! and the full-resolution capture frames. To make "what is
//! using the memory" answerable from the logs, this module reads the process
//! working set at labeled lifecycle points and on a periodic tick.
//!
//! Numbers come from mimalloc's [`mi_process_info`] rather than a separate
//! crate: the app already sets mimalloc as its global allocator, `current_rss`
//! is precise on Windows, and reading it from the same allocator keeps these
//! figures consistent with the `mi_collect` reclaim done on session stop.

use std::sync::Mutex;
use std::time::Duration;

use tokio::task::JoinHandle;

/// How often the periodic sampler logs process memory while a session runs.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(15);

/// Managed-state slot holding the active session's [`MemSampler`], so
/// `start_session` can install one and `stop_session` can tear it down. `Mutex`
/// (not async) because the critical section is a swap with no `.await`.
#[derive(Debug, Default)]
pub struct SharedMemSampler(Mutex<Option<MemSampler>>);

impl SharedMemSampler {
    /// Replace any existing sampler with a freshly spawned one (aborts the old).
    pub fn start(&self) {
        let sampler = MemSampler::spawn(SAMPLE_INTERVAL);
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(sampler);
        }
    }

    /// Stop and clear the current sampler, if any.
    pub fn stop(&self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.take();
        }
    }
}

/// A process working-set snapshot, all in bytes.
#[derive(Debug, Clone, Copy)]
pub struct MemSnapshot {
    /// Current working set (touched pages) — precise on Windows.
    pub current_rss: usize,
    /// Peak working set since process start.
    pub peak_rss: usize,
    /// Currently committed memory (backed by the page file).
    pub current_commit: usize,
}

/// Releases free glibc heap pages back to the OS after the MNN engines drop.
///
/// MNN's C++ tensor arenas allocate through glibc, not mimalloc, so the
/// `mi_collect(true)` call in session teardown cannot return them. In a paired
/// 1280x720 OCR lifecycle (three alternating runs, 30 s active, 60 s after
/// Stop, the engine drop forced onto another thread) this returned 18.5 MiB
/// PSS at +5 s and 19.0 MiB at +60 s; the trim itself cost 3 ms. It touches
/// only free chunks, never a live allocation. Other platforms and non-glibc
/// Linux targets are no-ops.
pub fn reclaim_native_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: malloc_trim has no preconditions; it only releases free
        // chunks from the process heap.
        #[allow(unsafe_code)]
        let returned = unsafe { malloc_trim(0) };
        tracing::debug!(returned, "released free glibc heap pages");
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)] // One libc declaration; the safe wrapper above is the only caller.
unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// Read the current process memory usage from mimalloc.
#[must_use]
pub fn snapshot() -> MemSnapshot {
    let mut current_rss = 0usize;
    let mut peak_rss = 0usize;
    let mut current_commit = 0usize;
    // SAFETY: `mi_process_info` has no preconditions; every out-param is a valid,
    // writable `usize`, and the unused ones are passed as null (allowed per the
    // documented nullable-out-param contract).
    #[allow(unsafe_code)]
    unsafe {
        libmimalloc_sys::mi_process_info(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut current_rss,
            &mut peak_rss,
            &mut current_commit,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    MemSnapshot {
        current_rss,
        peak_rss,
        current_commit,
    }
}

const fn to_mb(bytes: usize) -> u64 {
    (bytes / (1024 * 1024)) as u64
}

/// Log the current process memory usage tagged with `phase`, so a reader can
/// diff the resident set across session milestones (e.g. before/after the OCR
/// models load) and attribute the growth.
pub fn log_memory(phase: &str) {
    let s = snapshot();
    tracing::info!(
        phase,
        rss_mb = to_mb(s.current_rss),
        peak_rss_mb = to_mb(s.peak_rss),
        commit_mb = to_mb(s.current_commit),
        "process memory"
    );
}

/// A running periodic memory sampler. Dropping (or explicitly [`stop`](Self::stop)ing)
/// it aborts the background task, so it is tied to the session lifetime.
#[derive(Debug)]
pub struct MemSampler {
    handle: JoinHandle<()>,
}

impl MemSampler {
    /// Spawn a task that logs process memory every `interval` under
    /// `phase = "session:periodic"` until dropped/stopped. Used to watch
    /// steady-state usage (and catch slow growth) while a session runs.
    #[must_use]
    pub fn spawn(interval: Duration) -> Self {
        let handle = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            // Skip the immediate first tick; callers log a snapshot at start.
            ticker.tick().await;
            loop {
                ticker.tick().await;
                log_memory("session:periodic");
            }
        });
        Self { handle }
    }
}

impl Drop for MemSampler {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use super::reclaim_native_heap;

    #[test]
    fn reclaiming_an_idle_heap_is_safe() {
        reclaim_native_heap();
        reclaim_native_heap();
    }
}
