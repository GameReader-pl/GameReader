//! Production-path regression for the native-heap reclaim in session teardown.
//!
//! MNN's tensor arenas are C++ blocks allocated through glibc, so Rust's
//! allocator cannot stand in for them: `mi_collect` sees only Rust allocations.
//! This test installs an engine whose ownership is a plain glibc arena, drives
//! [`release_session_resources`] itself (not the trim helper), and checks that
//! stopping a session actually gives those pages back.
//!
//! The arena is allocated on a dedicated worker thread and freed during
//! teardown on the test thread, which is how the real path behaves: MNN grows
//! its arenas on an inference worker and the stop command drops the engines on
//! another thread. glibc returns a thread arena only when that thread is still
//! alive and `free` runs elsewhere, so this shape is what makes the assertion
//! depend on the teardown trim instead of on the allocator's automatic
//! `systrim`. The 32 KiB blocks also sit below the default mmap threshold, so
//! they land in the arena rather than in a directly unmapped mapping.
#![allow(unsafe_code)] // A raw libc arena is the only faithful MNN stand-in.

use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use gr_library::ZipVoicePackLoader;
use gr_ocr::{DetectedCrop, OcrError, OcrResult, SharedDetector, SharedRecognizer, TextDetector};
use image::DynamicImage;
use tauri::Manager;

use super::release_session_resources;

/// Below the default 128 KiB `M_MMAP_THRESHOLD`.
const BLOCK_BYTES: usize = 32 * 1024;
/// 64 MiB of freed arena. The assertion allows ~16 MiB of measurement noise.
const BLOCK_COUNT: usize = 2048;
const MIN_RETURNED_KIB: u64 = 48 * 1024;

unsafe extern "C" {
    fn malloc(bytes: usize) -> *mut std::ffi::c_void;
    fn free(block: *mut std::ffi::c_void);
}

/// Owns glibc blocks and releases them on drop, like an MNN engine's arena.
struct NativeArena {
    blocks: Vec<*mut u8>,
}

// SAFETY: every pointer is an exclusive malloc block owned by this value; the
// value moves between threads but is never shared, and `Drop` frees each block
// exactly once.
unsafe impl Send for NativeArena {}

impl NativeArena {
    /// Allocates on a worker thread that stays parked until [`WorkerArena`]
    /// drops, so the blocks belong to that thread's glibc arena.
    fn allocate_on_worker(count: usize) -> (Self, WorkerArena) {
        let (blocks_tx, blocks_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut blocks = Vec::with_capacity(count);
            for _ in 0..count {
                // SAFETY: malloc returns either null or a block of BLOCK_BYTES.
                let block = unsafe { malloc(BLOCK_BYTES) }.cast::<u8>();
                assert!(!block.is_null(), "native arena allocation failed");
                // Touch every page so the kernel backs the arena, as inference
                // does. SAFETY: the block is valid for BLOCK_BYTES writes.
                unsafe { std::ptr::write_bytes(block, 0xAB, BLOCK_BYTES) };
                blocks.push(block as usize);
            }
            blocks_tx.send(blocks).expect("test receives the arena");
            // Keep this thread (and its glibc arena) alive until the test is
            // done measuring. Dropping the guard releases it.
            let _ = release_rx.recv();
        });
        let blocks = blocks_rx
            .recv()
            .expect("worker allocates the arena")
            .into_iter()
            .map(|block| block as *mut u8)
            .collect();
        (
            Self { blocks },
            WorkerArena {
                release: release_tx,
                worker: Some(worker),
            },
        )
    }
}

impl Drop for NativeArena {
    fn drop(&mut self) {
        for block in self.blocks.drain(..) {
            // SAFETY: each block came from malloc and is freed exactly once.
            unsafe { free(block.cast()) };
        }
    }
}

impl std::fmt::Debug for NativeArena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeArena")
            .field("blocks", &self.blocks.len())
            .finish()
    }
}

/// Keeps the arena's owning thread alive until the test's measurements are done.
struct WorkerArena {
    release: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for WorkerArena {
    fn drop(&mut self) {
        let _ = self.release.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Debug)]
struct ArenaDetector {
    _arena: NativeArena,
}

impl TextDetector for ArenaDetector {
    fn detect(&self, _img: &DynamicImage) -> OcrResult<Vec<DetectedCrop>> {
        Err(OcrError::EngineNotLoaded)
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy)]
struct Resident {
    rss_kib: u64,
    pss_kib: u64,
}

fn resident() -> Resident {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").expect("smaps_rollup");
    let mut resident = Resident {
        rss_kib: 0,
        pss_kib: 0,
    };
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(value) = parts.next().and_then(|value| value.parse().ok()) else {
            continue;
        };
        match key {
            "Rss:" => resident.rss_kib = value,
            "Pss:" => resident.pss_kib = value,
            _ => {}
        }
    }
    resident
}

#[tokio::test]
async fn teardown_returns_freed_native_engine_pages() {
    let app = tauri::test::mock_app();
    app.manage(Arc::new(ZipVoicePackLoader::new(std::env::temp_dir())));
    let detector: SharedDetector = Arc::new(parking_lot::Mutex::new(None));
    let recognizer: SharedRecognizer = Arc::new(parking_lot::Mutex::new(None));
    app.manage(Arc::clone(&detector));
    app.manage(Arc::clone(&recognizer));

    let (arena, worker) = NativeArena::allocate_on_worker(BLOCK_COUNT);
    *detector.lock() = Some(Box::new(ArenaDetector { _arena: arena }));
    let loaded = resident();

    let started = Instant::now();
    release_session_resources(app.handle()).await;
    let stop_elapsed = started.elapsed();

    let stopped = resident();
    assert!(
        detector.lock().is_none(),
        "teardown must drop the detector engine"
    );
    assert!(
        recognizer.lock().is_none(),
        "teardown must drop the recognizer engine"
    );

    let returned_kib = loaded.pss_kib.saturating_sub(stopped.pss_kib);
    eprintln!(
        "native teardown: PSS {:.1} -> {:.1} MiB (returned {:.1} MiB), \
         RSS {:.1} -> {:.1} MiB, stop took {stop_elapsed:?}",
        loaded.pss_kib as f64 / 1024.0,
        stopped.pss_kib as f64 / 1024.0,
        returned_kib as f64 / 1024.0,
        loaded.rss_kib as f64 / 1024.0,
        stopped.rss_kib as f64 / 1024.0,
    );
    assert!(
        returned_kib >= MIN_RETURNED_KIB,
        "session teardown must return the freed native arena: \
         PSS {} -> {} KiB ({} KiB returned, want >= {}), RSS {} -> {} KiB, stop took {stop_elapsed:?}",
        loaded.pss_kib,
        stopped.pss_kib,
        returned_kib,
        MIN_RETURNED_KIB,
        loaded.rss_kib,
        stopped.rss_kib,
    );

    // A stopped session leaves the model slots empty for the next start's lazy
    // load; teardown on that already-empty state must stay a no-op.
    release_session_resources(app.handle()).await;

    drop(worker);
}
