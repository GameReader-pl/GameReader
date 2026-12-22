use crate::game_engines::ue4::mem::{
    is_safely_readable_n, is_valid_pointer, module_range, read_ptr, read_s32, read_u16, read_u32,
    scan_module_aligned,
};

use super::world::{world, Arena, ARENA_SIZE};

#[test]
fn readable_check_accepts_committed_memory_only() {
    let arena = world().arena;
    assert!(is_safely_readable_n(arena.0, 0x40));
    assert!(is_safely_readable_n(arena.addr(ARENA_SIZE - 8), 8));
    // Spills past the end of the region.
    assert!(!is_safely_readable_n(arena.addr(ARENA_SIZE - 8), 16));
    assert!(!is_safely_readable_n(arena.0, 0));
    assert!(!is_safely_readable_n(0x100, 4));
    // Reserved-but-free address space.
    assert!(!is_safely_readable_n(0x7fff_0000_0000, 4));
}

#[test]
fn scalar_readers_reject_low_addresses() {
    let arena = Arena::alloc(0x1000);
    arena.usize(0, 0x20000);
    arena.u32(8, 0xdead_beef);
    arena.u16(12, 0xbeef);
    unsafe {
        assert_eq!(read_ptr(arena.0), Some(0x20000));
        assert_eq!(read_ptr(arena.addr(16)), None, "null pointer value");
        assert_eq!(read_ptr(0x100), None);
        assert_eq!(read_u32(arena.addr(8)), Some(0xdead_beef));
        assert_eq!(read_u32(0x100), None);
        assert_eq!(read_s32(arena.addr(8)), Some(0xdead_beefu32 as i32));
        assert_eq!(read_s32(0x100), None);
        assert_eq!(read_u16(arena.addr(12)), Some(0xbeef));
        assert_eq!(read_u16(0x100), None);
    }
}

#[test]
fn pointer_validity_needs_alignment_and_height() {
    assert!(is_valid_pointer(0x20000));
    assert!(!is_valid_pointer(0x20004));
    assert!(!is_valid_pointer(0x8000));
}

#[test]
fn module_range_parses_a_pe_image() {
    let range = module_range(world().arena.0).expect("range");
    assert_eq!(range.size, ARENA_SIZE);
}

#[test]
fn module_range_rejects_malformed_headers() {
    let arena = world().arena;
    assert_eq!(module_range(0x1000), None, "unmapped");

    let bad = |patch: &dyn Fn(Arena)| {
        let copy = world().arena;
        patch(copy);
        module_range(copy.0)
    };
    assert_eq!(bad(&|a| a.u16(0, 0)), None, "no MZ");
    assert_eq!(bad(&|a| a.u32(0x3c, 0x10)), None, "e_lfanew too small");
    assert_eq!(bad(&|a| a.u32(0x3c, 0x8000)), None, "e_lfanew too large");
    assert_eq!(bad(&|a| a.u32(0x80, 0)), None, "no PE signature");
    assert_eq!(bad(&|a| a.u16(0x80 + 0x18, 0x1234)), None, "unknown magic");
    assert_eq!(
        bad(&|a| a.u32(0x80 + 0x18 + 0x38, 0x10)),
        None,
        "tiny image"
    );
    assert_eq!(
        bad(&|a| a.u16(0x80 + 0x18, 0x10b)).map(|r| r.size),
        Some(ARENA_SIZE)
    );
    assert!(module_range(arena.0).is_some());
}

#[test]
fn aligned_scan_offers_windows_and_stops_on_accept() {
    let arena = Arena::alloc(0x4000);
    let mut offered = Vec::new();
    let found = unsafe {
        scan_module_aligned(arena.0, 0x100, 0x20, |addr| {
            offered.push(addr);
            addr == arena.0 + 0x40
        })
    };
    assert_eq!(found, Some(arena.0 + 0x40));
    assert_eq!(offered.first(), Some(&arena.0));
    assert!(offered.iter().all(|addr| addr % 8 == 0));

    // Windows that would cross the end are never offered, and nothing accepted → None.
    let mut last = 0;
    let none = unsafe {
        scan_module_aligned(arena.0, 0x100, 0x20, |addr| {
            last = addr;
            false
        })
    };
    assert_eq!(none, None);
    assert_eq!(last, arena.0 + 0xe0);

    // Unmapped range yields nothing.
    let nothing = unsafe { scan_module_aligned(0x7fff_0000_0000, 0x1000, 8, |_| true) };
    assert_eq!(nothing, None);
}
