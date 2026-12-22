//! The x64 in-game runtime cdylib (`gr_hook_runtime_x64.dll`).
//!
//! Intentionally tiny: it is the `DllMain` entry point and nothing else. Every piece of
//! logic lives in [`gr_hook_runtime_core`] so it is written and tested once and shared with
//! the x86 build. This crate exists only because a cdylib compiles for a single target
//! triple (`x86_64-pc-windows-msvc` here).

use core::ffi::c_void;

/// Windows DLL entry point. Forwards process-attach to the runtime core, which disables
/// thread notifications and spawns the bootstrap thread. `reason == 1` is
/// `DLL_PROCESS_ATTACH`; we always return success.
#[no_mangle]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    gr_hook_runtime_core::dllmain(module as isize, reason);
    1
}
