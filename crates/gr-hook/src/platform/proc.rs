//! Windows process architecture detection (the only `unsafe` in `gr-hook`). Used to decide
//! which arch toolchain (runtime DLL + injector) matches the chosen game process.

use gr_hook_ipc::HookArch;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
use windows_sys::Win32::System::Threading::{
    IsWow64Process2, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;

/// Why `process_arch` could not determine a process's architecture.
#[derive(Debug, Clone, Copy)]
pub enum ProcessArchError {
    /// `OpenProcess` / `IsWow64Process2` failed with `ERROR_ACCESS_DENIED` — the process very
    /// likely still exists (protected-process / anti-cheat, integrity-level mismatch), so
    /// reporting it as "no longer running" would be misleading.
    AccessDenied,
    /// Any other failure code — the common case being a pid that no longer exists. The Win32
    /// code is logged at classification time rather than carried; nothing acts on it.
    NotFound,
}

/// Resolve the toolchain arch for a running process per the arch matrix: a 32-bit (I386)
/// image → x86; everything else (native x64, or x64/x86 emulated on ARM64) → x64.
pub fn process_arch(pid: u32) -> Result<HookArch, ProcessArchError> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(classify_last_error(pid));
    }

    let mut process_machine: u16 = 0;
    let mut native_machine: u16 = 0;
    let ok = unsafe { IsWow64Process2(handle, &mut process_machine, &mut native_machine) };
    // Classify before `CloseHandle`, which can clobber the thread's last-error.
    // `process_machine == I386` ⇒ a 32-bit image (WOW64 / ARM64 x86-emulation). `UNKNOWN`
    // (0) ⇒ running natively as `native_machine` (x64 or ARM64) ⇒ x64 toolchain.
    let result = if ok == 0 {
        Err(classify_last_error(pid))
    } else if process_machine == IMAGE_FILE_MACHINE_I386 {
        Ok(HookArch::X86)
    } else {
        Ok(HookArch::X64)
    };
    unsafe { CloseHandle(handle) };
    result
}

fn classify_last_error(pid: u32) -> ProcessArchError {
    let code = unsafe { GetLastError() };
    if code == ERROR_ACCESS_DENIED {
        ProcessArchError::AccessDenied
    } else {
        tracing::debug!(
            pid,
            code,
            "process_arch failed; treating process as no longer running"
        );
        ProcessArchError::NotFound
    }
}
