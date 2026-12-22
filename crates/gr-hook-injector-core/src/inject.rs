//! Classic same-arch DLL injection: allocate the DLL path in the target, then run
//! `LoadLibraryW` there via `CreateRemoteThread`. Because the injector and target share an
//! architecture, `LoadLibraryW`'s address in our process equals the target's (kernel32 is
//! mapped at the same base process-wide), so no WOW64 export-table parsing is needed.

use core::ffi::c_void;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, OpenProcess, WaitForSingleObject,
    LPTHREAD_START_ROUTINE, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE,
};

use crate::error::InjectError;

/// Wait at most this long for the remote `LoadLibraryW` to finish.
const LOAD_TIMEOUT_MS: u32 = 15_000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// Inject `dll_path` into the process `pid` (same architecture as this injector).
pub fn inject(pid: u32, dll_path: &Path) -> Result<(), InjectError> {
    let path_str = dll_path
        .to_str()
        .ok_or_else(|| InjectError::other("runtime DLL path is not valid UTF-8"))?;
    let path_wide = wide(path_str);
    let path_bytes = path_wide.len() * core::mem::size_of::<u16>();

    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ;

    // SAFETY: standard Win32 calls with checked return values; the process handle is closed
    // on every path below.
    let process = unsafe { OpenProcess(access, 0, pid) };
    if process.is_null() {
        let error = last_error();
        let message = format!("OpenProcess({pid}) failed (error {error})");
        // Access denied is the signature of an elevated (or otherwise more-privileged)
        // target. It is reported distinctly so the host can retry the spawn elevated instead
        // of failing the session.
        return Err(if error == ERROR_ACCESS_DENIED {
            InjectError::AccessDenied(message)
        } else {
            InjectError::Other(message)
        });
    }

    let result = unsafe { inject_into(process, &path_wide, path_bytes) };
    unsafe { CloseHandle(process) };
    result
}

unsafe fn inject_into(
    process: HANDLE,
    path_wide: &[u16],
    path_bytes: usize,
) -> Result<(), InjectError> {
    let remote = VirtualAllocEx(
        process,
        core::ptr::null(),
        path_bytes,
        MEM_COMMIT | MEM_RESERVE,
        PAGE_READWRITE,
    );
    if remote.is_null() {
        return Err(InjectError::other(format!(
            "VirtualAllocEx failed (error {})",
            last_error()
        )));
    }

    let mut written: usize = 0;
    let wrote = WriteProcessMemory(
        process,
        remote,
        path_wide.as_ptr() as *const c_void,
        path_bytes,
        &mut written,
    );
    if wrote == 0 || written != path_bytes {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        return Err(InjectError::other(format!(
            "WriteProcessMemory failed (error {})",
            last_error()
        )));
    }

    let kernel32 = GetModuleHandleW(wide("kernel32.dll").as_ptr());
    if kernel32.is_null() {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        return Err(InjectError::other("GetModuleHandleW(kernel32.dll) failed"));
    }
    let load_library = GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8);
    if load_library.is_none() {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        return Err(InjectError::other("GetProcAddress(LoadLibraryW) failed"));
    }
    let start: LPTHREAD_START_ROUTINE = core::mem::transmute(load_library);

    let thread = CreateRemoteThread(
        process,
        core::ptr::null(),
        0,
        start,
        remote,
        0,
        core::ptr::null_mut(),
    );
    if thread.is_null() {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        return Err(InjectError::other(format!(
            "CreateRemoteThread failed (error {})",
            last_error()
        )));
    }

    let wait = WaitForSingleObject(thread, LOAD_TIMEOUT_MS);
    let mut exit_code: u32 = 0;
    GetExitCodeThread(thread, &mut exit_code);
    CloseHandle(thread);
    VirtualFreeEx(process, remote, 0, MEM_RELEASE);

    if wait != WAIT_OBJECT_0 {
        return Err(InjectError::other("remote LoadLibraryW thread timed out"));
    }
    // Exit code is the low 32 bits of the returned HMODULE; zero means LoadLibraryW failed.
    if exit_code == 0 {
        return Err(InjectError::other(
            "remote LoadLibraryW returned NULL (DLL failed to load)",
        ));
    }
    Ok(())
}
