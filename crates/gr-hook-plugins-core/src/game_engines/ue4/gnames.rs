// GNames (FNameEntryAllocator) scanning and FName resolution.
// Ported from the vuxify reference (`vuxhook-dll-core/src/engines/unreal4/gnames.rs`).

use super::constants::{
    FNAME_BLOCKS_OFFSET, FNAME_BLOCK_SHIFT, FNAME_HEADER_LEN_MASK, FNAME_HEADER_WIDE_FLAG,
    FNAME_OFFSET_MASK, FNAME_STRIDE_SHIFT,
};
use super::mem::{
    is_safely_readable_n, is_valid_pointer, module_range, read_ptr, read_u16, read_u32,
    scan_module_aligned,
};

/// Validate that `addr` likely points to an FNameEntryAllocator whose first entry is the
/// canonical `None` name.
unsafe fn check_gnames(addr: usize) -> bool {
    // addr..addr+0x18 are guaranteed readable by scan_module_aligned's region window.
    unsafe {
        let current_block = match read_u32(addr + 0x08) {
            Some(v) => v,
            None => return false,
        };
        if current_block > 4095 {
            return false;
        }

        let cursor = match read_u32(addr + 0x0c) {
            Some(v) => v,
            None => return false,
        };
        if !(1..=0x40000).contains(&cursor) {
            return false;
        }

        let block0 = match read_ptr(addr + 0x10) {
            Some(p) => p,
            None => return false,
        };
        // Need 6 bytes: 2 for the FNameEntry header + 4 name characters.
        if !is_valid_pointer(block0) || !is_safely_readable_n(block0, 6) {
            return false;
        }

        let header = match read_u16(block0) {
            Some(v) => v,
            None => return false,
        };
        let len = (header >> 6) & FNAME_HEADER_LEN_MASK;
        let is_wide = (header & FNAME_HEADER_WIDE_FLAG) != 0;
        if len != 4 || is_wide {
            return false;
        }

        let name_buf: [u8; 4] =
            std::array::from_fn(|i| std::ptr::read_volatile((block0 + 2 + i) as *const u8));
        name_buf == *b"None"
    }
}

/// Find the FNameEntryAllocator (GNames) by scanning readable data ranges of the module
/// at `module_base`.
pub(super) fn find_gnames(module_base: usize) -> Option<usize> {
    let range = module_range(module_base)?;
    unsafe { scan_module_aligned(range.base, range.size, 0x18, |addr| check_gnames(addr)) }
}

/// Resolve an FName from its comparison index via the FNameEntryAllocator at
/// `name_allocator`.
pub(super) unsafe fn resolve_fname(comparison_index: u32, name_allocator: usize) -> Option<String> {
    unsafe {
        let block_index = ((comparison_index >> FNAME_BLOCK_SHIFT) & 0xffff) as usize;
        let block_offset = ((comparison_index & FNAME_OFFSET_MASK) as usize) << FNAME_STRIDE_SHIFT;

        if block_index > 8191 {
            return None;
        }

        let blocks_ptr = name_allocator + FNAME_BLOCKS_OFFSET;
        if !is_safely_readable_n(blocks_ptr, 1) {
            return None;
        }

        // block_index reaches up to 8191, i.e. up to 0xFFF8 bytes past blocks_ptr —
        // far beyond the 1-byte check above, so the computed slot needs its own guard.
        let block_slot = blocks_ptr + block_index * 8;
        if !is_safely_readable_n(block_slot, size_of::<usize>()) {
            return None;
        }
        let block_ptr = read_ptr(block_slot)?;
        if !is_valid_pointer(block_ptr) || !is_safely_readable_n(block_ptr, 1) {
            return None;
        }

        let entry_ptr = block_ptr + block_offset;
        // entry_ptr may be far from the validated block start — check before reading.
        if !is_safely_readable_n(entry_ptr, 2) {
            return None;
        }
        let header = read_u16(entry_ptr)?;
        let is_wide = (header & FNAME_HEADER_WIDE_FLAG) != 0;
        let len = ((header >> 6) & FNAME_HEADER_LEN_MASK) as usize;
        if len == 0 || len > 1024 {
            return None;
        }

        let name_data = entry_ptr + 2;
        let char_size = if is_wide { 2usize } else { 1usize };
        // Validate the full name payload before creating a slice from raw memory.
        if !is_safely_readable_n(name_data, len * char_size) {
            return None;
        }
        if is_wide {
            let slice = std::slice::from_raw_parts(name_data as *const u16, len);
            String::from_utf16(slice).ok()
        } else {
            let slice = std::slice::from_raw_parts(name_data as *const u8, len);
            Some(String::from_utf8_lossy(slice).into_owned())
        }
    }
}
