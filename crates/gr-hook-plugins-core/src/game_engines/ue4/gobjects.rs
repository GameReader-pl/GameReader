// GObjects (TUObjectArray) scanning and validation.
// Ported from the vuxify reference (`vuxhook-dll-core/src/engines/unreal4/gobjects.rs`).

use super::constants::{
    TUOBJECTARRAY_Objects, UOBJECT_InternalIndex, CHUNK_SIZE, FUOBJECTITEM_STRIDE,
};
use super::mem::{
    is_safely_readable_n, is_valid_pointer, module_range, read_ptr, read_s32, scan_module_aligned,
};
use crate::PluginHost;

/// Rejection counters for the scan-summary log — one `find_gobjects` pass, one snapshot.
#[derive(Debug, Default)]
struct ScanStats {
    candidates: usize,
    header_fail: usize,
    elements_fail: usize,
    objects_ptr_fail: usize,
    chunk_fail: usize,
    chunk0_fail: usize,
    uobj_fail: usize,
    index_fail: usize,
}

fn has_valid_gobject_header(
    max_elements: i32,
    num_elements: i32,
    max_chunks: i32,
    num_chunks: i32,
) -> bool {
    (1..=0x80).contains(&num_chunks)
        && (6..=0x2000).contains(&max_chunks)
        && num_elements > 0x800
        && max_elements > 0x10000
        && num_elements <= max_elements
        && num_chunks <= max_chunks
        && max_elements % 0x10 == 0
}

fn has_valid_elements_per_chunk(
    max_elements: i32,
    num_elements: i32,
    max_chunks: i32,
    num_chunks: i32,
) -> bool {
    let elements_per_chunk = max_elements / max_chunks;
    (0x8000..=0x80000).contains(&elements_per_chunk)
        && elements_per_chunk % 0x10 == 0
        && num_elements / elements_per_chunk + 1 == num_chunks
        && max_elements / elements_per_chunk == max_chunks
}

unsafe fn has_valid_object_chunks(objects_ptr: usize, num_chunks: i32) -> bool {
    for chunk_index in 0..num_chunks {
        let Some(chunk_ptr) = (unsafe { read_ptr(objects_ptr + chunk_index as usize * 8) }) else {
            return false;
        };
        if !is_safely_readable_n(chunk_ptr, 1) {
            return false;
        }
    }
    true
}

unsafe fn check_gobjects(addr: usize, stats: &mut ScanStats) -> bool {
    unsafe {
        stats.candidates += 1;
        // addr..addr+0x20 are guaranteed readable by scan_module_aligned's region window.
        let header = addr + 0x10;
        let max_elements = match read_s32(header) {
            Some(v) => v,
            None => return false,
        };
        let num_elements = match read_s32(header + 0x04) {
            Some(v) => v,
            None => return false,
        };
        let max_chunks = match read_s32(header + 0x08) {
            Some(v) => v,
            None => return false,
        };
        let num_chunks = match read_s32(header + 0x0c) {
            Some(v) => v,
            None => return false,
        };

        if !has_valid_gobject_header(max_elements, num_elements, max_chunks, num_chunks) {
            stats.header_fail += 1;
            return false;
        }
        if !has_valid_elements_per_chunk(max_elements, num_elements, max_chunks, num_chunks) {
            stats.elements_fail += 1;
            return false;
        }

        let objects_ptr = match read_ptr(addr + TUOBJECTARRAY_Objects) {
            Some(p) => p,
            None => {
                stats.objects_ptr_fail += 1;
                return false;
            }
        };
        // Validate the chunk-pointer array's first byte before any reads into it.
        if !is_valid_pointer(objects_ptr) || !is_safely_readable_n(objects_ptr, 1) {
            stats.objects_ptr_fail += 1;
            return false;
        }

        if !has_valid_object_chunks(objects_ptr, num_chunks) {
            stats.chunk_fail += 1;
            return false;
        }

        let chunk0 = match read_ptr(objects_ptr) {
            Some(p) => p,
            None => {
                stats.chunk0_fail += 1;
                return false;
            }
        };
        // item5 = chunk0 + 5*0x18 = +120; read_ptr reads 8 bytes → need 128 bytes.
        if !is_valid_pointer(chunk0) || !is_safely_readable_n(chunk0, 0x80) {
            stats.chunk0_fail += 1;
            return false;
        }

        let item5 = chunk0 + 5 * FUOBJECTITEM_STRIDE;
        let uobj5 = match read_ptr(item5) {
            Some(p) => p,
            None => {
                stats.uobj_fail += 1;
                return false;
            }
        };
        // InternalIndex is at +0x0c (4 bytes) → need 16 bytes total from uobj5.
        if !is_valid_pointer(uobj5) || !is_safely_readable_n(uobj5, 0x10) {
            stats.uobj_fail += 1;
            return false;
        }

        let internal_index = match read_s32(uobj5 + UOBJECT_InternalIndex) {
            Some(v) => v,
            None => {
                stats.index_fail += 1;
                return false;
            }
        };
        if internal_index != 5 {
            stats.index_fail += 1;
            return false;
        }

        true
    }
}

/// Find the TUObjectArray (GObjects) by scanning readable data ranges of the module at
/// `module_base`. Failures log a rejection-counter summary via `host`.
pub(super) fn find_gobjects(host: &PluginHost, module_base: usize) -> Option<usize> {
    let Some(range) = module_range(module_base) else {
        host.warn(&format!(
            "UE4 GObjects scan: no valid module range at {module_base:#x}"
        ));
        return None;
    };
    host.info(&format!(
        "UE4 GObjects scan: module base={:#x} size={:#x}",
        range.base, range.size
    ));

    let mut stats = ScanStats::default();
    let result = unsafe {
        scan_module_aligned(range.base, range.size, 0x20, |addr| {
            check_gobjects(addr, &mut stats)
        })
    };
    if result.is_none() {
        host.warn(&format!(
            "UE4 GObjects scan summary: candidates={} header_fail={} elements_fail={} \
             objects_ptr_fail={} chunk_fail={} chunk0_fail={} uobj_fail={} index_fail={}",
            stats.candidates,
            stats.header_fail,
            stats.elements_fail,
            stats.objects_ptr_fail,
            stats.chunk_fail,
            stats.chunk0_fail,
            stats.uobj_fail,
            stats.index_fail,
        ));
    }
    result
}

/// Read a UObject pointer from the TUObjectArray at the given index.
pub(super) unsafe fn read_object_array_entry(objects_ptr: usize, index: i32) -> Option<usize> {
    if index < 0 {
        return None;
    }
    let idx = index as usize;
    let chunk_index = idx / CHUNK_SIZE;
    let item_index = idx % CHUNK_SIZE;

    let chunk_slot = objects_ptr.checked_add(chunk_index.checked_mul(8)?)?;
    if !is_safely_readable_n(chunk_slot, size_of::<usize>()) {
        return None;
    }
    let chunk_ptr = unsafe { read_ptr(chunk_slot) }?;

    let item_slot = chunk_ptr.checked_add(item_index.checked_mul(FUOBJECTITEM_STRIDE)?)?;
    if !is_safely_readable_n(item_slot, size_of::<usize>()) {
        return None;
    }
    unsafe { read_ptr(item_slot) }
}

#[cfg(test)]
mod tests {
    use super::{has_valid_elements_per_chunk, has_valid_gobject_header};

    #[test]
    fn accepts_a_plausible_chunked_array_header() {
        // 64 * 0x10000 elements per chunk geometry, partially filled.
        assert!(has_valid_gobject_header(0x40_0000, 0x20_0000, 64, 33));
        assert!(has_valid_elements_per_chunk(0x40_0000, 0x20_0000, 64, 33));
    }

    #[test]
    fn rejects_empty_or_misaligned_headers() {
        assert!(!has_valid_gobject_header(0, 0, 0, 0));
        // max_elements not a multiple of 0x10.
        assert!(!has_valid_gobject_header(0x1_0001, 0x1000, 32, 1));
        // num_elements exceeding max_elements.
        assert!(!has_valid_gobject_header(0x10000, 0x2_0000, 32, 3));
        // elements_per_chunk outside the expected window.
        assert!(!has_valid_elements_per_chunk(0x8_0000, 0x2_0000, 64, 33));
    }
}
