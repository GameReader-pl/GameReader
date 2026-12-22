//! DLL entry point: get off the loader lock, then hand over to the session loop.
//!
//! `DllMain` runs under the loader lock and only ever fires `DLL_PROCESS_ATTACH` once per
//! process, so all real work happens on a thread we spawn here — and that thread has to
//! outlast any single host session (see [`crate::session_loop`]).

use core::ffi::c_void;
use std::fs;

use windows_sys::Win32::Foundation::{CloseHandle, HMODULE};
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{CreateThread, GetCurrentProcessId};

/// Entry called by the cdylib shim's `DllMain` on `DLL_PROCESS_ATTACH`. Disables thread
/// notifications and spawns the bootstrap thread (real work must not run under the loader
/// lock). Returns `true` so `DllMain` reports success.
pub fn dllmain(module: isize, reason: u32) -> bool {
    if reason == DLL_PROCESS_ATTACH {
        unsafe {
            DisableThreadLibraryCalls(module as HMODULE);
            let handle = CreateThread(
                core::ptr::null(),
                0,
                Some(init_thread),
                core::ptr::null(),
                0,
                core::ptr::null_mut(),
            );
            if !handle.is_null() {
                // We don't join the bootstrap thread; release our handle reference.
                CloseHandle(handle);
            }
        }
    }
    true
}

unsafe extern "system" fn init_thread(_param: *mut c_void) -> u32 {
    bootstrap();
}

/// Top-level bootstrap: serve host sessions for the rest of the process's life. Never
/// returns, and never panics across the FFI boundary — failures are reported through the pipe
/// or the `%TEMP%` fallback log, and the loop carries on.
pub fn bootstrap() -> ! {
    // The pipe name is derived purely from our pid, so no shared temp/filesystem state is
    // needed to rendezvous with the host.
    let pid = unsafe { GetCurrentProcessId() };
    crate::session_loop::serve(pid)
}

/// Append a diagnostic to `%TEMP%\gr_hook_runtime_<pid>.log`, the one channel that works when
/// the pipe itself is the problem. The host reads this file to explain a connect timeout.
pub(crate) fn fallback_log(message: &str) {
    let pid = unsafe { GetCurrentProcessId() };
    let path = std::env::temp_dir().join(format!("gr_hook_runtime_{pid}.log"));
    let _ = fs::write(path, message);
}
