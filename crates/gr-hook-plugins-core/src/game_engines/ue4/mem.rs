//! Shared guarded memory reads, the PE module-range parse, and the aligned page-walk
//! scan used by the GObjects/GNames discovery passes. Ported from the vuxify reference
//! (`vuxhook-dll-core` memory helpers); addresses are plain `usize` because the plugin
//! lives inside the game process and reads its own address space.
//!
//! The scalar readers only guard the address's plausibility (`VALID_PTR_MIN`); callers
//! that have not pre-validated the page must check [`is_safely_readable_n`] first —
//! that is the contract the scan-window guarantees build on.

use std::mem::MaybeUninit;

use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOPY,
};

use super::constants::VALID_PTR_MIN;

const PE_DOS_MAGIC: u16 = 0x5A4D;
const PE_SIGNATURE: u32 = 0x0000_4550;
const PE_OPT_MAGIC_32: u16 = 0x10B;
const PE_OPT_MAGIC_64: u16 = 0x20B;

/// Base + `SizeOfImage` extent of a mapped PE image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ModuleRange {
    pub base: usize,
    pub size: usize,
}

/// `true` when `[addr, addr+size)` lies inside a single committed, readable region.
pub(super) fn is_safely_readable_n(addr: usize, size: usize) -> bool {
    if addr < VALID_PTR_MIN || size == 0 {
        return false;
    }

    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { MaybeUninit::zeroed().assume_init() };
    let result = unsafe {
        VirtualQuery(
            addr as *const _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if result == 0 || mbi.State != MEM_COMMIT || mbi.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }

    matches!(
        mbi.Protect & 0xFF,
        PAGE_READONLY
            | PAGE_READWRITE
            | PAGE_WRITECOPY
            | PAGE_EXECUTE_READ
            | PAGE_EXECUTE_READWRITE
            | PAGE_EXECUTE_WRITECOPY
    ) && addr.saturating_add(size) <= (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize)
}

/// Read a pointer-sized word, rejecting nulls and implausibly low addresses.
pub(super) unsafe fn read_ptr(addr: usize) -> Option<usize> {
    if addr < VALID_PTR_MIN {
        return None;
    }
    let val = unsafe { std::ptr::read_volatile(addr as *const usize) };
    if val < VALID_PTR_MIN {
        return None;
    }
    Some(val)
}

/// Read a `u32` scalar.
pub(super) unsafe fn read_u32(addr: usize) -> Option<u32> {
    if addr < VALID_PTR_MIN {
        return None;
    }
    unsafe { Some(std::ptr::read_volatile(addr as *const u32)) }
}

/// Read an `i32` scalar.
pub(super) unsafe fn read_s32(addr: usize) -> Option<i32> {
    if addr < VALID_PTR_MIN {
        return None;
    }
    unsafe { Some(std::ptr::read_volatile(addr as *const i32)) }
}

/// Read a `u16` scalar.
pub(super) unsafe fn read_u16(addr: usize) -> Option<u16> {
    if addr < VALID_PTR_MIN {
        return None;
    }
    unsafe { Some(std::ptr::read_volatile(addr as *const u16)) }
}

/// `addr >= VALID_PTR_MIN` and 8-byte aligned — the shape of UE allocator arrays.
pub(super) fn is_valid_pointer(addr: usize) -> bool {
    addr >= VALID_PTR_MIN && addr.is_multiple_of(8)
}

/// Base and `SizeOfImage` of the PE image mapped at `base`, parsed in place.
pub(super) fn module_range(base: usize) -> Option<ModuleRange> {
    if !is_safely_readable_n(base, 0x40) {
        return None;
    }
    if unsafe { read_u16(base) } != Some(PE_DOS_MAGIC) {
        return None;
    }

    let e_lfanew = unsafe { read_u32(base + 0x3C) }? as usize;
    if !(0x40..=0x4000).contains(&e_lfanew) {
        return None;
    }

    let nt = base.checked_add(e_lfanew)?;
    // Signature (4) + file header (20) reach the optional-header magic; identical
    // offsets for PE32 and PE32+.
    if !is_safely_readable_n(nt, 0x1A) {
        return None;
    }
    if unsafe { read_u32(nt) } != Some(PE_SIGNATURE) {
        return None;
    }

    let opt = nt + 0x18;
    let magic = unsafe { read_u16(opt) }?;
    // `SizeOfImage` sits at optional-header offset 0x38 in both PE32 and PE32+.
    let size_of_image = match magic {
        PE_OPT_MAGIC_32 | PE_OPT_MAGIC_64 => {
            if !is_safely_readable_n(opt, 0x3C) {
                return None;
            }
            unsafe { read_u32(opt + 0x38) }? as usize
        }
        _ => return None,
    };
    if !(0x1000..=0x4000_0000).contains(&size_of_image) {
        return None;
    }

    Some(ModuleRange {
        base,
        size: size_of_image,
    })
}

/// A data page the GObjects/GNames walks may read (no execute-only).
fn is_readable_page(protect: u32) -> bool {
    if protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }
    matches!(
        protect & 0xFF,
        PAGE_READONLY | PAGE_READWRITE | PAGE_WRITECOPY
    )
}

/// Walk committed, readable pages of `[base, base+size)`, calling `visitor` at 8-byte
/// aligned addresses. `window` is how many bytes the visitor may read at each candidate,
/// so only addresses whose full window fits inside the validated region are offered.
/// Returns the first address the visitor accepts.
pub(super) unsafe fn scan_module_aligned<F>(
    base: usize,
    size: usize,
    window: usize,
    mut visitor: F,
) -> Option<usize>
where
    F: FnMut(usize) -> bool,
{
    let mut current = base;
    let end = base.saturating_add(size);

    unsafe {
        while current < end {
            let mut mbi: MEMORY_BASIC_INFORMATION = MaybeUninit::zeroed().assume_init();
            let result = VirtualQuery(
                current as *const _,
                &mut mbi,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            if result == 0 {
                break;
            }

            if mbi.State == MEM_COMMIT && is_readable_page(mbi.Protect) {
                let region_start = current.max(base);
                let region_end = (current + mbi.RegionSize).min(end);
                let mut scan_addr = (region_start + 7) & !7;

                while scan_addr + window <= region_end {
                    if visitor(scan_addr) {
                        return Some(scan_addr);
                    }
                    scan_addr += 8;
                }
            }

            current += mbi.RegionSize;
        }
    }

    None
}
