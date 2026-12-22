//! The shared MNN runtime: one thread pool and one static memory pool for
//! every model in the process.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::config::RuntimeConfig;
use crate::error::MnnResult;
use crate::ffi::raw::RuntimeHandle;

pub(crate) struct RuntimeInner {
    handle: RuntimeHandle,
    /// MNN's CPU thread pool is a process-global singleton keyed by CPU mask
    /// (`ThreadPool::init` / `gInstances`), and it admits only
    /// `MNN_THREAD_POOL_MAX_TASKS` (2) concurrent task groups. Serializing runs
    /// here is also what we want on the merits: two simultaneous N-thread
    /// inferences on an N-core machine oversubscribe and both finish later than
    /// the same two run back to back.
    run_lock: Mutex<()>,
}

impl RuntimeInner {
    pub(crate) fn handle(&self) -> &RuntimeHandle {
        &self.handle
    }

    pub(crate) fn lock_for_run(&self) -> MutexGuard<'_, ()> {
        // A poisoned lock means a previous inference panicked. MNN state is not
        // corrupted by a Rust panic on our side of the boundary, so recover
        // rather than propagate the poison into every later frame.
        self.run_lock.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Shared inference configuration plus the lock that serializes runs. Cheap to
/// clone; every clone refers to the same configuration and the same lock.
///
/// Build one per process and pass it to every [`crate::Model`]. Note what this
/// does *not* do: it does not hand MNN a shared `RuntimeInfo`. Doing so would
/// also share MNN's memory pool, letting a newly created session free an older
/// one's tensor buffers — fatal for a [`crate::SessionPool`], which keeps every
/// bucketed session live at once. MNN's thread pool is global regardless, so
/// nothing is lost by letting each session own its arena.
#[derive(Clone)]
pub struct Runtime {
    inner: Arc<RuntimeInner>,
    config: RuntimeConfig,
}

impl Runtime {
    /// Creates a runtime with the given configuration.
    ///
    /// # Errors
    /// Returns [`crate::MnnError::SessionCreateFailed`] if MNN rejects the
    /// configuration — most likely an unavailable forward type.
    pub fn new(config: RuntimeConfig) -> MnnResult<Self> {
        let handle = RuntimeHandle::new(&config)?;
        tracing::info!(
            threads = config.num_thread,
            precision = ?config.precision,
            memory = ?config.memory,
            "MNN runtime created"
        );
        Ok(Self {
            inner: Arc::new(RuntimeInner {
                handle,
                run_lock: Mutex::new(()),
            }),
            config,
        })
    }

    /// The configuration this runtime was built with.
    #[must_use]
    pub fn config(&self) -> RuntimeConfig {
        self.config
    }

    pub(crate) fn inner(&self) -> &Arc<RuntimeInner> {
        &self.inner
    }
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}
