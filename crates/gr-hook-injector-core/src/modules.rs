//! "Is the runtime already in there?" — a toolhelp snapshot of the target's loaded modules.
//!
//! This lives in the **injector**, not the host, on purpose: the injector is the process that
//! runs elevated when the game does, and a medium-integrity host cannot snapshot an elevated
//! game's modules at all. It is the second line of defence behind the host's pipe probe — by
//! the time we get here the host has already established that no resident runtime answered.

use core::mem::zeroed;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};

/// `CreateToolhelp32Snapshot` returns this while the target is still mapping modules; MSDN
/// documents retrying as the correct response.
const ERROR_BAD_LENGTH: u32 = 24;

/// How many times to re-take a snapshot that failed with `ERROR_BAD_LENGTH`.
const SNAPSHOT_ATTEMPTS: usize = 3;

/// `true` when a module with this file name is loaded in `pid`.
///
/// Compared by **file name**, case-insensitively, never by full path: two copies of the
/// runtime mapped into one process would both derive the same pid-based pipe name and fight
/// over the host's server, so any copy counts as "already loaded".
///
/// Returns `Err` when the target cannot be snapshotted at all (gone, or not enough
/// privilege). The caller treats that as "unknown" and injects anyway — `LoadLibraryW` is
/// idempotent, so a redundant injection is harmless.
pub fn is_module_loaded(pid: u32, file_name: &str) -> Result<bool, String> {
    // SAFETY: standard toolhelp usage — the snapshot handle is checked and closed on every
    // path, and `MODULEENTRY32W` is zeroed with `dwSize` set before the first call.
    unsafe {
        let snapshot = take_snapshot(pid)?;

        let mut entry: MODULEENTRY32W = zeroed();
        entry.dwSize = core::mem::size_of::<MODULEENTRY32W>() as u32;

        let mut found = false;
        if Module32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if module_name(&entry.szModule).eq_ignore_ascii_case(file_name) {
                    found = true;
                    break;
                }
                if Module32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
        Ok(found)
    }
}

unsafe fn take_snapshot(pid: u32) -> Result<windows_sys::Win32::Foundation::HANDLE, String> {
    let mut last_error = 0;
    for _ in 0..SNAPSHOT_ATTEMPTS {
        // Both flags so a 32-bit target is covered when the snapshot is taken from a
        // 64-bit-capable caller.
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        if snapshot != INVALID_HANDLE_VALUE && !snapshot.is_null() {
            return Ok(snapshot);
        }
        last_error = GetLastError();
        if last_error != ERROR_BAD_LENGTH {
            break;
        }
    }
    Err(format!(
        "CreateToolhelp32Snapshot({pid}) failed (error {last_error})"
    ))
}

/// Decode a `MODULEENTRY32W::szModule` field, which is a NUL-terminated UTF-16 buffer.
fn module_name(raw: &[u16]) -> String {
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..end])
}

#[cfg(test)]
mod tests {
    use super::{is_module_loaded, module_name};

    fn own_pid() -> u32 {
        std::process::id()
    }

    #[test]
    fn finds_a_module_loaded_in_our_own_process() {
        assert_eq!(is_module_loaded(own_pid(), "kernel32.dll"), Ok(true));
    }

    #[test]
    fn module_lookup_is_case_insensitive() {
        assert_eq!(is_module_loaded(own_pid(), "KERNEL32.DLL"), Ok(true));
    }

    #[test]
    fn reports_false_for_a_module_that_is_not_loaded() {
        assert_eq!(
            is_module_loaded(own_pid(), "gr_definitely_not_loaded.dll"),
            Ok(false)
        );
    }

    #[test]
    fn unreachable_process_is_an_error_not_a_panic() {
        // A pid that cannot be snapshotted must surface as `Err` so the caller falls back to
        // injecting rather than wrongly concluding "already loaded".
        assert!(is_module_loaded(0xFFFF_FFF0, "kernel32.dll").is_err());
    }

    #[test]
    fn module_name_stops_at_the_nul() {
        let mut raw = [0u16; 8];
        for (slot, ch) in raw.iter_mut().zip("a.dll".encode_utf16()) {
            *slot = ch;
        }
        assert_eq!(module_name(&raw), "a.dll");
    }
}
