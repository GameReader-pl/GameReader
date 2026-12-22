//! The process-wide tokio runtime Tauri runs on, and the helper startup uses to
//! run async work on it from the synchronous `setup` hook.

use std::future::Future;

use tauri::async_runtime;

/// Tauri's default async runtime spawns one tokio worker thread per CPU core.
/// The command pipeline is `spawn_blocking`-heavy (OCR, capture, DB I/O all
/// run on the blocking pool), so a handful of async workers is enough; fewer
/// resident worker-thread stacks lowers idle baseline RSS.
const CAPPED_ASYNC_WORKERS: usize = 2;

/// Stack reserved for every runtime worker and blocking-pool thread. The OCR
/// and database startup paths are deep enough to overflow tokio's 2 MiB
/// default in unoptimised builds. Windows only reserves this address space and
/// commits pages on demand, so resident memory is unaffected.
const ASYNC_THREAD_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Installs the capped runtime as Tauri's async runtime.
///
/// Must run before anything touches `tauri::async_runtime` (including
/// `Builder::default()`), since the runtime is a set-once singleton.
///
/// # Panics
///
/// Panics if tokio cannot build the runtime (thread creation failed).
pub(crate) fn install() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(CAPPED_ASYNC_WORKERS)
        .thread_stack_size(ASYNC_THREAD_STACK_BYTES)
        .enable_all()
        .build()
        .expect("failed to build capped tokio runtime");
    async_runtime::set(runtime.handle().clone());
    // `async_runtime::set` only stores a `Handle`; the `Runtime` itself must
    // outlive the app or its worker threads shut down under Tauri. Leak it —
    // this runs once per process and the runtime is meant to live until exit.
    std::mem::forget(runtime);
}

/// Drives `future` to completion on a runtime worker while the caller blocks.
///
/// `block_on` alone would poll it on the calling thread, and the main thread's
/// stack (1 MiB on Windows) is too small for database work. A panic inside
/// `future` comes back as an error so `setup` can fail with a message instead
/// of panicking a second time on the main thread.
pub(crate) fn block_on_worker<F>(future: F) -> tauri::Result<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    async_runtime::block_on(async_runtime::spawn(future))
}
