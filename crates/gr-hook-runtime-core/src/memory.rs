//! Safe in-process memory reads. The runtime lives *inside* the game, so "reading the
//! game's memory" is just reading our own address space — but we go through
//! `ReadProcessMemory` (on our own process handle) so an invalid address returns an error
//! instead of faulting and crashing the game.

use core::ffi::c_void;

use gr_hook_abi::HookError;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Read exactly `len` bytes from `addr`, erroring if any byte is unreadable.
pub fn read_bytes(addr: usize, len: usize) -> Result<Vec<u8>, HookError> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let mut buf = vec![0u8; len];
    let mut read: usize = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            buf.as_mut_ptr() as *mut c_void,
            len,
            &mut read,
        )
    };
    if ok == 0 || read != len {
        return Err(HookError::memory(format!(
            "failed to read {len} bytes at {addr:#x} (read {read})"
        )));
    }
    Ok(buf)
}
