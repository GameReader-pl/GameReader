use gr_hook_abi::LogLevel;

use crate::game_engines::ue4::gnames::{find_gnames, resolve_fname};
use crate::game_engines::ue4::gobjects::{find_gobjects, read_object_array_entry};
use crate::game_engines::ue4::process_event::find_process_event;
use crate::game_engines::ue4::Unreal4Engine;
use crate::test_support::mock_host;

use super::serial;
use super::world::{world, Arena, CODE_AT, GNAMES_AT, GOBJECTS_AT, NAMES_AT};

#[test]
fn finds_gnames_and_resolves_names() {
    let w = world();
    let gnames = find_gnames(w.arena.0).expect("gnames");
    assert_eq!(gnames, w.arena.addr(GNAMES_AT));
    unsafe {
        assert_eq!(resolve_fname(0, gnames).as_deref(), Some("None"));
        assert_eq!(
            resolve_fname(w.class_ci, gnames).as_deref(),
            Some("UI_BP_Subtitle_C")
        );
        assert_eq!(resolve_fname(w.wide_ci, gnames).as_deref(), Some("Wide"));
        // Block slot 1 is empty, block index beyond the table, and a zero-length entry.
        assert_eq!(resolve_fname(1 << 16, gnames), None);
        assert_eq!(resolve_fname(9000 << 16, gnames), None);
        assert_eq!(resolve_fname(0x1ff0, gnames), None);
    }

    // An entry whose payload runs past the end of the readable region.
    let edge = world();
    let last = edge.arena.addr(super::world::ARENA_SIZE - 8);
    edge.arena.usize(GNAMES_AT + 0x10, last);
    edge.arena.u16(super::world::ARENA_SIZE - 8, 100 << 6);
    unsafe {
        assert_eq!(resolve_fname(0, edge.arena.addr(GNAMES_AT)), None);
    }
}

#[test]
fn gnames_scan_rejects_lookalikes() {
    let missing = |patch: &dyn Fn(Arena)| {
        let w = world();
        patch(w.arena);
        find_gnames(w.arena.0)
    };
    assert_eq!(
        missing(&|a| a.u32(GNAMES_AT + 0x08, 5000)),
        None,
        "block count"
    );
    assert_eq!(missing(&|a| a.u32(GNAMES_AT + 0x0c, 0)), None, "cursor");
    assert_eq!(
        missing(&|a| a.usize(GNAMES_AT + 0x10, 0)),
        None,
        "block pointer"
    );
    assert_eq!(missing(&|a| a.u16(NAMES_AT, 3 << 6)), None, "name length");
    assert_eq!(
        missing(&|a| a.u16(NAMES_AT, (4 << 6) | 1)),
        None,
        "wide flag"
    );
    assert_eq!(
        missing(&|a| a.bytes(NAMES_AT + 2, b"Nope")),
        None,
        "name text"
    );
    assert_eq!(find_gnames(0x1000), None, "unmapped module");
}

#[test]
fn finds_gobjects_and_reads_entries() {
    let w = world();
    let (host, _state) = mock_host();
    let gobjects = find_gobjects(&host, w.arena.0).expect("gobjects");
    assert_eq!(gobjects, w.arena.addr(GOBJECTS_AT));
    let objects = w.arena.addr(super::world::CHUNK_TABLE_AT);
    unsafe {
        assert_eq!(read_object_array_entry(objects, 1), Some(w.ufunction));
        assert_eq!(read_object_array_entry(objects, -1), None);
        assert_eq!(read_object_array_entry(objects, 200), None, "empty item");
        // Second chunk slot is null.
        assert_eq!(read_object_array_entry(objects, 0x10000), None);
        assert_eq!(read_object_array_entry(usize::MAX - 4, 0x10000), None);
    }
}

#[test]
fn gobjects_scan_logs_why_it_failed() {
    let (host, state) = mock_host();
    assert_eq!(find_gobjects(&host, 0x1000), None);
    assert!(state.logged(LogLevel::Warn, "no valid module range"));

    let rejected = |patch: &dyn Fn(Arena)| {
        let w = world();
        patch(w.arena);
        find_gobjects(&host, w.arena.0)
    };
    assert_eq!(
        rejected(&|a| a.u32(GOBJECTS_AT + 0x1c, 7)),
        None,
        "chunk count"
    );
    assert_eq!(
        rejected(&|a| a.u32(GOBJECTS_AT + 0x10, 0x60010)),
        None,
        "geometry"
    );
    assert_eq!(
        rejected(&|a| a.usize(GOBJECTS_AT, 0)),
        None,
        "objects pointer"
    );
    assert_eq!(
        rejected(&|a| a.usize(GOBJECTS_AT, 0x20000)),
        None,
        "unmapped table"
    );
    assert_eq!(
        rejected(&|a| a.usize(super::world::CHUNK_TABLE_AT, 0)),
        None,
        "chunk 0"
    );
    assert_eq!(
        rejected(&|a| a.usize(super::world::CHUNK0_AT + 5 * 0x18, 0)),
        None,
        "item 5"
    );
    assert_eq!(
        rejected(&|a| a.u32(super::world::OBJECTS_AT + 5 * 0x40 + 0x0c, 6)),
        None,
        "internal index"
    );
    assert!(state.logged(LogLevel::Warn, "scan summary"));
}

#[test]
fn finds_process_event_through_the_vtable() {
    let w = world();
    let gobjects = w.arena.addr(GOBJECTS_AT);
    assert_eq!(
        unsafe { find_process_event(gobjects) },
        Some((w.process_event, 0xB0))
    );

    let shifted = world();
    shifted.arena.bytes(CODE_AT + 0x10, &[0; 10]);
    shifted.arena.bytes(
        CODE_AT + 0x20,
        &[0xf7, 0xff, 0xb8, 0, 0, 0, 0x00, 0x04, 0, 0],
    );
    assert_eq!(
        unsafe { find_process_event(shifted.arena.addr(GOBJECTS_AT)) },
        Some((shifted.process_event, 0xB8)),
        "alternate FunctionFlags offset"
    );

    let none = world();
    none.arena.bytes(CODE_AT + 0x10, &[0; 10]);
    assert_eq!(
        unsafe { find_process_event(none.arena.addr(GOBJECTS_AT)) },
        None
    );

    let empty = world();
    empty.arena.u32(GOBJECTS_AT + 0x14, 0);
    assert_eq!(
        unsafe { find_process_event(empty.arena.addr(GOBJECTS_AT)) },
        None
    );

    let no_objects = world();
    no_objects.arena.usize(super::world::CHUNK0_AT, 0);
    for i in 0..super::world::OBJECT_COUNT {
        no_objects
            .arena
            .usize(super::world::CHUNK0_AT + i * 0x18, 0);
    }
    assert_eq!(
        unsafe { find_process_event(no_objects.arena.addr(GOBJECTS_AT)) },
        None
    );
}

#[test]
fn initialize_discovers_once_then_reuses_anchors() {
    let _serial = serial();
    let w = world();
    let (host, state) = mock_host();

    let first = Unreal4Engine::initialize(&host, w.arena.0).expect("engine");
    assert_eq!(first.process_event_addr, w.process_event);
    assert!(state.logged(LogLevel::Info, "GObjects at"));
    assert!(state.logged(LogLevel::Info, "ProcessEvent at"));

    let again = Unreal4Engine::initialize(&host, w.arena.0).expect("cached");
    assert_eq!(again.gnames_addr, first.gnames_addr);
    assert!(state.logged(LogLevel::Info, "reusing engine anchors"));
}

#[test]
fn initialize_fails_at_each_missing_anchor() {
    let _serial = serial();
    let (host, _state) = mock_host();
    assert!(Unreal4Engine::initialize(&host, 0x1000).is_none());

    let no_gnames = world();
    no_gnames.arena.u32(GNAMES_AT + 0x0c, 0);
    assert!(Unreal4Engine::initialize(&host, no_gnames.arena.0).is_none());

    let no_process_event = world();
    no_process_event.arena.bytes(CODE_AT + 0x10, &[0; 10]);
    assert!(Unreal4Engine::initialize(&host, no_process_event.arena.0).is_none());
}
