// ProcessEvent finding: vtable scanning with pattern matching.
// Ported from the vuxify reference (`vuxhook-dll-core/src/engines/unreal4/process_event.rs`).

use super::constants::{
    TUOBJECTARRAY_NumElements, TUOBJECTARRAY_Objects, PROCESS_EVENT_FN_FLAGS_OFFSET,
    PROCESS_EVENT_VTABLE_END, PROCESS_EVENT_VTABLE_START,
};
use super::gobjects::read_object_array_entry;
use super::mem::{is_safely_readable_n, read_ptr, read_s32};

const PROCESS_EVENT_SCAN_SIZE: usize = 0x400;
const PROCESS_EVENT_FLAG_OFFSET_CANDIDATES: &[u32] = &[
    PROCESS_EVENT_FN_FLAGS_OFFSET,
    PROCESS_EVENT_FN_FLAGS_OFFSET + 0x08,
    PROCESS_EVENT_FN_FLAGS_OFFSET + 0x10,
];

/// Build the ProcessEvent identification pattern.
/// The pattern matches `test edi, <fnFlagsOffset>` followed by `add byte ptr [rax], al`.
fn build_process_event_pattern(fn_flags_offset: u32) -> [u8; 10] {
    let offset_bytes = fn_flags_offset.to_le_bytes();
    [
        0xf7, // test edi
        0xff, // (part of `test edi, imm32` encoding in specific context)
        offset_bytes[0],
        offset_bytes[1],
        offset_bytes[2],
        offset_bytes[3],
        0x00, // add byte ptr [rax], al (context-dependent)
        0x04,
        0x00,
        0x00,
    ]
}

/// Check if the bytes at a function address match the ProcessEvent pattern.
fn matches_process_event_pattern(bytes: &[u8], pattern: &[u8]) -> bool {
    if bytes.len() < pattern.len() {
        return false;
    }

    for window_start in 0..=bytes.len() - pattern.len() {
        let mut matches = true;
        for i in 0..pattern.len() {
            // Byte index 1 is a wildcard, matching the JavaScript helper's -1 slot.
            if i == 1 {
                continue;
            }
            if bytes[window_start + i] != pattern[i] {
                matches = false;
                break;
            }
        }

        if matches {
            return true;
        }
    }

    false
}

/// Find the ProcessEvent function address by scanning the vtable of the first
/// valid UObject in GObjects. Also returns the `UFunction::FunctionFlags` offset its
/// `FUNC_Native` test revealed, which is `sizeof(UStruct)` for this build.
pub(super) unsafe fn find_process_event(gobjects_addr: usize) -> Option<(usize, usize)> {
    unsafe {
        let objects_ptr = read_ptr(gobjects_addr + TUOBJECTARRAY_Objects)?;
        let num_elements = read_s32(gobjects_addr + TUOBJECTARRAY_NumElements)?;
        if num_elements <= 0 {
            return None;
        }

        let uobj0 = find_first_object(objects_ptr, num_elements)?;

        let vtable_ptr = read_ptr(uobj0)?;

        for &flag_offset in PROCESS_EVENT_FLAG_OFFSET_CANDIDATES {
            let pattern = build_process_event_pattern(flag_offset);

            for slot in PROCESS_EVENT_VTABLE_START..PROCESS_EVENT_VTABLE_END {
                let Some(func_ptr) = read_ptr(vtable_ptr + slot * 8) else {
                    continue;
                };
                if !is_safely_readable_n(func_ptr, PROCESS_EVENT_SCAN_SIZE) {
                    continue;
                }

                let bytes =
                    std::slice::from_raw_parts(func_ptr as *const u8, PROCESS_EVENT_SCAN_SIZE);
                if matches_process_event_pattern(bytes, &pattern) {
                    return Some((func_ptr, flag_offset as usize));
                }
            }
        }

        None
    }
}

fn find_first_object(objects_ptr: usize, num_elements: i32) -> Option<usize> {
    let limit = num_elements.min(100);
    (0..limit).find_map(|index| unsafe { read_object_array_entry(objects_ptr, index) })
}

#[cfg(test)]
mod tests {
    use super::{
        build_process_event_pattern, matches_process_event_pattern, PROCESS_EVENT_SCAN_SIZE,
    };

    #[test]
    fn matches_pattern_inside_function_body() {
        let pattern = build_process_event_pattern(0xB0);
        let mut bytes = vec![0x90; 0x40];
        let offset = 0x12;
        bytes[offset..offset + pattern.len()].copy_from_slice(&pattern);

        assert!(matches_process_event_pattern(&bytes, &pattern));
    }

    #[test]
    fn wildcard_byte_is_ignored() {
        let pattern = build_process_event_pattern(0xB0);
        let mut bytes = pattern.to_vec();
        bytes[1] = 0x7F;

        assert!(matches_process_event_pattern(&bytes, &pattern));
    }

    #[test]
    fn scans_full_function_window() {
        let pattern = build_process_event_pattern(0xB0);
        let mut bytes = vec![0x90; PROCESS_EVENT_SCAN_SIZE];
        let offset = 0x180;
        bytes[offset..offset + pattern.len()].copy_from_slice(&pattern);

        assert!(matches_process_event_pattern(&bytes, &pattern));
    }
}
