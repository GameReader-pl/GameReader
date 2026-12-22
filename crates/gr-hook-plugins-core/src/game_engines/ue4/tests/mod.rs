mod discovery;
mod hook;
mod mem;
mod readers;
mod reflection;
mod world;

use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};

use super::{DISCOVERED, HOOK_STATE, TRAMPOLINE};

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter keeps its hook state in process-wide statics, so tests that touch them run
/// one at a time, each starting from a clean slate.
pub(super) fn serial() -> MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    HOOK_STATE
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    HOOK_STATE.clear_poison();
    TRAMPOLINE.store(0, Ordering::Release);
    *DISCOVERED.write().unwrap_or_else(|e| e.into_inner()) = None;
    guard
}
