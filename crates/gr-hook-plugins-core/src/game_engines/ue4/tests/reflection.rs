//! Name-based reflection lookups against the synthetic world, and the site resolvers.

use gr_hook_abi::HookError;

use crate::game_engines::ue4::{constructor_body, SignatureSite, Unreal4Engine};
use crate::test_support::mock_host;

use super::serial;
use super::world::{world, CLASS_CONSTRUCTOR_AT, CONSTRUCTOR_BODY_AT, THUNK_AT};

#[test]
fn native_function_reads_the_exec_thunk_of_a_native_ufunction() {
    let _serial = serial();
    let w = world();
    let (host, _state) = mock_host();
    let engine = Unreal4Engine::initialize(&host, w.arena.0).expect("engine");

    assert_eq!(
        engine.native_function("Helper", "Check"),
        Ok(w.arena.addr(THUNK_AT))
    );
    let not_found = |result: Result<usize, HookError>, needle: &str| {
        let err = result.expect_err(needle).to_string();
        assert!(err.contains(needle), "{err}");
    };
    not_found(engine.native_function("Other", "Check"), "not found");
    not_found(engine.native_function("Helper", "Missing"), "not found");
    not_found(
        engine.native_function("Helper", "BlueprintOnly"),
        "not native",
    );
    not_found(
        engine.native_function("Helper", "Outside"),
        "outside the game image",
    );
}

#[test]
fn class_constructor_requires_a_class_object() {
    let _serial = serial();
    let w = world();
    let (host, _state) = mock_host();
    let engine = Unreal4Engine::initialize(&host, w.arena.0).expect("engine");

    assert_eq!(
        engine.class_constructor("Helper"),
        Ok(w.arena.addr(CLASS_CONSTRUCTOR_AT))
    );
    // `Check` exists but is a UFunction, not a UClass.
    assert!(engine.class_constructor("Check").is_err());
    assert!(engine.class_constructor("Missing").is_err());
}

#[test]
fn constructor_body_follows_both_tail_call_shapes() {
    let (host, state) = mock_host();
    // jnz +0x100 from the end of the 12-byte guarded form.
    state.map(
        0x1000,
        vec![0x48, 0x8B, 0x09, 0x48, 0x85, 0xC9, 0x0F, 0x85, 0, 1, 0, 0],
    );
    // jmp -0x10 from the end of the 8-byte direct form.
    let mut direct = vec![0x48, 0x8B, 0x09, 0xE9];
    direct.extend((-0x10i32).to_le_bytes());
    direct.extend([0xCC; 4]);
    state.map(0x2000, direct);
    // Constructor inlined: not a tail call.
    state.map(
        0x3000,
        vec![0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0, 0, 0, 0, 0, 0],
    );

    assert_eq!(constructor_body(&host, 0x1000), 0x1000 + 12 + 0x100);
    assert_eq!(constructor_body(&host, 0x2000), 0x2000 + 8 - 0x10);
    assert_eq!(constructor_body(&host, 0x3000), 0x3000);
    assert_eq!(constructor_body(&host, 0x9000), 0x9000);
}

#[test]
fn constructor_body_follows_the_world_stub() {
    let w = world();
    let (host, state) = mock_host();
    let at = w.arena.addr(CLASS_CONSTRUCTOR_AT);
    // mock_host serves bytes it was given; copy the stub out of the arena.
    let stub = unsafe { std::slice::from_raw_parts(at as *const u8, 12) }.to_vec();
    state.map(at, stub);
    assert_eq!(
        constructor_body(&host, at),
        w.arena.addr(CONSTRUCTOR_BODY_AT)
    );
}

#[test]
fn signature_site_needs_a_unique_or_hinted_match() {
    let (host, state) = mock_host();
    let site = SignatureSite {
        label: "funnel",
        signature: "40 53 ?? 57",
        rva_hint: 0x200,
    };

    assert!(site
        .resolve(&host, 0x1000)
        .unwrap_err()
        .to_string()
        .contains("not found"));
    *state.aob_matches.lock().unwrap() = vec![0x1500];
    assert_eq!(site.resolve(&host, 0x1000), Ok(0x1500));
    *state.aob_matches.lock().unwrap() = vec![0x1100, 0x1200];
    assert_eq!(site.resolve(&host, 0x1000), Ok(0x1200));
    let err = site.resolve(&host, 0x2000).unwrap_err().to_string();
    assert!(err.contains("ambiguous (2 matches"), "{err}");
}
