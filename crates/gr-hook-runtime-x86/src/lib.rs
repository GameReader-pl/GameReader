//! The x86 in-game runtime cdylib (`gr_hook_runtime_x86.dll`).
//!
//! Identical to the x64 shim except for its target triple (`i686-pc-windows-msvc`); all
//! logic lives in [`gr_hook_runtime_core`]. Used to hook 32-bit games (including under
//! WOW64 / Windows-on-ARM x86 emulation).

use core::ffi::c_void;

/// Windows DLL entry point. Forwards process-attach to the runtime core, which disables
/// thread notifications and spawns the bootstrap thread. `reason == 1` is
/// `DLL_PROCESS_ATTACH`; we always return success.
#[no_mangle]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    gr_hook_runtime_core::dllmain(module as isize, reason);
    1
}
