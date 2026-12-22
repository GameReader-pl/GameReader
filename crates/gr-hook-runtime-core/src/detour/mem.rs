//! Patching writes to live code pages.
//!
//! The hook site is inside the game's `.text`, which is mapped executable-but-not-writable.
//! Every write here re-protects, copies, flushes the instruction cache, and restores the
//! original protection — code the CPU may already have prefetched must not be left stale.

use windows_sys::core::BOOL;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_PROTECTION_FLAGS, PAGE_READONLY,
    PAGE_READWRITE, PAGE_WRITECOPY,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Upgrade `new_protect` to its executable equivalent when the page was already executable.
///
/// Dropping the execute bit even briefly would fault any other thread executing the function
/// we are patching, so a read/write request over executable memory becomes read/write/execute.
fn adjust_execute(old_protect: PAGE_PROTECTION_FLAGS, new_protect: PAGE_PROTECTION_FLAGS) -> u32 {
    const EXECUTE_FLAGS: u32 =
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;

    if (old_protect & EXECUTE_FLAGS) != 0 {
        match new_protect {
            PAGE_READONLY => PAGE_EXECUTE_READ,
            PAGE_READWRITE => PAGE_EXECUTE_READWRITE,
            PAGE_WRITECOPY => PAGE_EXECUTE_WRITECOPY,
            other => other,
        }
    } else {
        new_protect
    }
}

/// `VirtualProtect` over `address..address + size`, preserving the execute bit.
///
/// # Safety
/// `address` must point into a mapped region of this process.
unsafe fn virtual_protect_same_execute(
    address: *mut u8,
    size: usize,
    new_protect: PAGE_PROTECTION_FLAGS,
    old_protect_out: *mut PAGE_PROTECTION_FLAGS,
) -> BOOL {
    unsafe {
        let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        if VirtualQuery(
            address as _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        ) == 0
        {
            return 0;
        }
        let adjusted = adjust_execute(mbi.Protect, new_protect);
        VirtualProtect(address as _, size, adjusted, old_protect_out)
    }
}

/// Write `len` bytes from `src` over `target`, returning the bytes that were there before.
///
/// Returns `None` if the page could not be made writable. Callers install patches only with
/// every other thread suspended, so the copy itself never races.
///
/// # Safety
/// `target` must be a valid, mapped, `len`-byte code range, and `src` must be readable for
/// `len` bytes.
pub(crate) unsafe fn write_memory(target: *mut u8, src: *const u8, len: usize) -> Option<Vec<u8>> {
    if target.is_null() || src.is_null() || len == 0 {
        return None;
    }

    unsafe {
        let mut old_protect: PAGE_PROTECTION_FLAGS = 0;
        if virtual_protect_same_execute(target, len, PAGE_READWRITE, &mut old_protect) == 0 {
            return None;
        }

        let mut orig = vec![0u8; len];
        std::ptr::copy_nonoverlapping(target as *const u8, orig.as_mut_ptr(), len);
        std::ptr::copy_nonoverlapping(src, target, len);

        // The patched bytes may already sit in an instruction cache line on another core.
        FlushInstructionCache(GetCurrentProcess(), target as _, len);

        let mut discarded: PAGE_PROTECTION_FLAGS = 0;
        VirtualProtect(target as _, len, old_protect, &mut discarded);

        Some(orig)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_bit_is_preserved_when_requesting_write() {
        assert_eq!(
            adjust_execute(PAGE_EXECUTE_READ, PAGE_READWRITE),
            PAGE_EXECUTE_READWRITE
        );
        assert_eq!(
            adjust_execute(PAGE_EXECUTE_WRITECOPY, PAGE_READONLY),
            PAGE_EXECUTE_READ
        );
    }

    #[test]
    fn non_executable_pages_are_left_alone() {
        assert_eq!(
            adjust_execute(PAGE_READONLY, PAGE_READWRITE),
            PAGE_READWRITE
        );
    }

    #[test]
    fn writing_over_a_plain_buffer_round_trips() {
        let mut buf = [0xAAu8; 8];
        let patch = [0xBBu8; 8];
        let orig = unsafe { write_memory(buf.as_mut_ptr(), patch.as_ptr(), buf.len()) }
            .expect("write to a heap buffer must succeed");
        assert_eq!(orig, vec![0xAA; 8]);
        assert_eq!(buf, [0xBB; 8]);
    }

    #[test]
    fn zero_length_and_null_are_rejected() {
        let mut buf = [0u8; 4];
        assert!(unsafe { write_memory(buf.as_mut_ptr(), buf.as_ptr(), 0) }.is_none());
        assert!(unsafe { write_memory(std::ptr::null_mut(), buf.as_ptr(), 4) }.is_none());
    }
}
