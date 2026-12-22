//! Last-resort relay space: unused padding inside the target's own module.
//!
//! A 5-byte `E9 rel32` patch has to reach its relay, and in Hogwarts Legacy the entire ±2GB
//! window around `ProcessEvent` has been observed with **zero** free regions — the game's
//! allocator has reserved all of it, so there is simply nothing to `VirtualAlloc`.
//!
//! But one span of executable memory is always in range by construction: the module being
//! hooked. Every PE section is mapped rounded up to `SectionAlignment`, and the bytes between a
//! section's `VirtualSize` and that boundary are alignment padding — mapped and executable, but
//! not code, not referenced, and never executed. Fourteen of them are all a relay needs.
//!
//! This is deliberately the *last* option tried. It writes into the game's image rather than
//! into memory we own, so it only runs when the alternative is no hook at all. Two guards keep
//! it honest: the bytes must currently be pure padding (`00` or `CC`), and the original
//! contents are restored when the hook is dropped.

use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOPY,
};

use super::mem::write_memory;

/// `IMAGE_SCN_MEM_EXECUTE`.
const SECTION_EXECUTABLE: u32 = 0x2000_0000;

/// Bytes a compiler leaves behind as padding. Anything else means we found real content.
const PADDING_BYTES: [u8; 2] = [0x00, 0xCC];

/// Keep the relay this far from the last real instruction, so a disassembler walking off the
/// end of the section still hits padding rather than our stub.
const PADDING_LEAD_IN: usize = 16;

/// Borrowed padding inside a loaded module, restored when dropped.
pub(crate) struct RelayCave {
    addr: *mut u8,
    original: Vec<u8>,
}

impl RelayCave {
    pub fn ptr(&self) -> *mut u8 {
        self.addr
    }
}

impl Drop for RelayCave {
    fn drop(&mut self) {
        // Best effort: put the padding back so the image matches its file again.
        unsafe { write_memory(self.addr, self.original.as_ptr(), self.original.len()) };
    }
}

impl std::fmt::Debug for RelayCave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayCave")
            .field("addr", &self.addr)
            .field("len", &self.original.len())
            .finish()
    }
}

/// Is `addr..addr + len` committed and executable right now?
fn is_committed_executable(addr: usize, len: usize) -> bool {
    const EXECUTABLE: u32 =
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;

    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let queried = unsafe {
        VirtualQuery(
            addr as _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 || mbi.State != MEM_COMMIT || (mbi.Protect & EXECUTABLE) == 0 {
        return false;
    }
    let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
    addr.saturating_add(len) <= region_end
}

/// Is `addr..addr + len` committed and safe to read?
///
/// `module_of` only reports an allocation base; for a reserved-but-uncommitted region that
/// address is not readable, so every header read below is gated on this.
fn is_committed_readable(addr: usize, len: usize) -> bool {
    const READABLE: u32 = PAGE_READONLY
        | PAGE_READWRITE
        | PAGE_WRITECOPY
        | PAGE_EXECUTE
        | PAGE_EXECUTE_READ
        | PAGE_EXECUTE_READWRITE
        | PAGE_EXECUTE_WRITECOPY;

    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let queried = unsafe {
        VirtualQuery(
            addr as _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0
        || mbi.State != MEM_COMMIT
        || (mbi.Protect & READABLE) == 0
        || (mbi.Protect & PAGE_GUARD) != 0
    {
        return false;
    }
    let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
    addr.saturating_add(len) <= region_end
}

/// Read a little-endian integer from a mapped image.
///
/// # Safety
/// `addr` must be readable for the width of `T`.
unsafe fn read_at<T: Copy>(addr: usize) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

/// The module that `addr` belongs to, via its allocation base.
fn module_of(addr: usize) -> Option<usize> {
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let queried = unsafe {
        VirtualQuery(
            addr as _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 {
        return None;
    }
    let base = mbi.AllocationBase as usize;
    (base != 0).then_some(base)
}

/// Alignment-padding ranges at the tail of every executable section of the module at `base`.
fn executable_section_padding(base: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    // The headers live in the first mapped page; anything not readable there is not a module.
    if base == 0 || !is_committed_readable(base, 0x1000) {
        return ranges;
    }

    // IMAGE_DOS_HEADER
    if unsafe { read_at::<u16>(base) } != 0x5A4D {
        return ranges; // not "MZ"
    }
    let e_lfanew = unsafe { read_at::<u32>(base + 0x3C) } as usize;
    if e_lfanew == 0 || e_lfanew > 0x1000 {
        return ranges;
    }

    // IMAGE_NT_HEADERS
    let nt = base + e_lfanew;
    if unsafe { read_at::<u32>(nt) } != 0x0000_4550 {
        return ranges; // not "PE\0\0"
    }
    let number_of_sections = unsafe { read_at::<u16>(nt + 0x06) } as usize;
    let size_of_optional = unsafe { read_at::<u16>(nt + 0x14) } as usize;
    if number_of_sections == 0 || number_of_sections > 96 || size_of_optional == 0 {
        return ranges;
    }

    // IMAGE_OPTIONAL_HEADER.SectionAlignment
    let section_alignment = unsafe { read_at::<u32>(nt + 0x18 + 0x20) } as usize;
    if !section_alignment.is_power_of_two() {
        return ranges;
    }

    let sections = nt + 0x18 + size_of_optional;
    if !is_committed_readable(sections, number_of_sections * 40) {
        return ranges;
    }
    for index in 0..number_of_sections {
        let header = sections + index * 40;
        let virtual_size = unsafe { read_at::<u32>(header + 0x08) } as usize;
        let virtual_address = unsafe { read_at::<u32>(header + 0x0C) } as usize;
        let characteristics = unsafe { read_at::<u32>(header + 0x24) };

        if characteristics & SECTION_EXECUTABLE == 0 || virtual_size == 0 {
            continue;
        }

        let content_end = base + virtual_address + virtual_size;
        let mapped_end = base + virtual_address + virtual_size.next_multiple_of(section_alignment);
        if mapped_end > content_end {
            ranges.push((content_end, mapped_end));
        }
    }

    ranges
}

/// Borrow `len` bytes of padding inside `target`'s module, writing `contents` into them.
///
/// Returns `None` when the module has no usable padding — the caller then has no way to place a
/// reachable relay and must report failure.
pub(crate) fn claim_relay_cave(
    target: usize,
    contents: &[u8],
    in_reach: impl Fn(usize) -> bool,
) -> Option<RelayCave> {
    let len = contents.len();
    let base = module_of(target)?;

    for (start, end) in executable_section_padding(base) {
        // Skip the first bytes after real code, and align so the stub starts on a tidy boundary.
        let scan_from = start.checked_add(PADDING_LEAD_IN)?;
        let mut addr = scan_from.next_multiple_of(16);

        while addr.saturating_add(len) <= end {
            if !in_reach(addr) || !is_committed_executable(addr, len) {
                addr += 16;
                continue;
            }

            // Only take bytes that are unmistakably padding. This also stops a second hook from
            // stealing a cave the first one is already using.
            let candidate = unsafe { std::slice::from_raw_parts(addr as *const u8, len) };
            if !candidate.iter().all(|b| PADDING_BYTES.contains(b)) {
                addr += 16;
                continue;
            }

            if let Some(original) = unsafe { write_memory(addr as *mut u8, contents.as_ptr(), len) }
            {
                return Some(RelayCave {
                    addr: addr as *mut u8,
                    original,
                });
            }
            addr += 16;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own_module() -> usize {
        module_of(own_module as fn() -> usize as usize).expect("our own module has a base")
    }

    #[test]
    fn finds_the_module_containing_an_address() {
        let base = own_module();
        assert_ne!(base, 0);
        // A module always starts with "MZ".
        assert_eq!(unsafe { read_at::<u16>(base) }, 0x5A4D);
    }

    #[test]
    fn a_stack_address_is_not_mistaken_for_a_module() {
        // Stack memory has an allocation base, but no PE header — parsing must bail, not crash.
        let local = 0u64;
        let base = module_of(&local as *const u64 as usize).expect("stack has an allocation base");
        assert!(executable_section_padding(base).is_empty());
    }

    #[test]
    fn locates_executable_padding_in_our_own_image() {
        let ranges = executable_section_padding(own_module());
        assert!(!ranges.is_empty(), "test binary has no executable padding");
        for (start, end) in ranges {
            assert!(end > start);
            assert!(
                is_committed_executable(start, 1),
                "{start:#x} not executable"
            );
        }
    }

    #[test]
    fn claims_padding_and_restores_it_on_drop() {
        let target = own_module() + 0x1000;
        let stub = [0xFFu8, 0x25, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];

        let (addr, before) = {
            let cave = claim_relay_cave(target, &stub, |_| true).expect("claim a cave");
            let addr = cave.ptr() as usize;
            let written = unsafe { std::slice::from_raw_parts(cave.ptr(), stub.len()) }.to_vec();
            assert_eq!(written, stub, "the stub must actually land in the cave");
            (addr, written)
        };

        // Dropping restored the padding, so the bytes are no longer our stub.
        let after = unsafe { std::slice::from_raw_parts(addr as *const u8, stub.len()) };
        assert_ne!(after, before.as_slice());
        assert!(after.iter().all(|b| PADDING_BYTES.contains(b)));
    }

    #[test]
    fn respects_the_reachability_predicate() {
        let target = own_module() + 0x1000;
        let stub = [0u8; 14];
        // Nothing is reachable, so no cave may be claimed.
        assert!(claim_relay_cave(target, &stub, |_| false).is_none());
    }

    #[test]
    fn two_caves_do_not_overlap() {
        let target = own_module() + 0x1000;
        let first = claim_relay_cave(target, &[0x90u8; 14], |_| true).expect("first cave");
        let second = claim_relay_cave(target, &[0x90u8; 14], |_| true).expect("second cave");
        assert_ne!(first.ptr(), second.ptr());
    }
}
