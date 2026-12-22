use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use gr_hook_abi::LogLevel;

use crate::game_engines::ue4::{process_event_detour, Unreal4Engine, HOOK_STATE, TRAMPOLINE};
use crate::test_support::mock_host;

use super::serial;
use super::world::{null, world, World};

static MATCHES: AtomicUsize = AtomicUsize::new(0);
static LAST_PARMS: AtomicUsize = AtomicUsize::new(0);
static ORIGINALS: AtomicUsize = AtomicUsize::new(0);
static OTHER_MATCHES: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_match(parms: *mut c_void) {
    MATCHES.fetch_add(1, Ordering::SeqCst);
    LAST_PARMS.store(parms as usize, Ordering::SeqCst);
}

unsafe extern "C" fn on_other_match(_parms: *mut c_void) {
    OTHER_MATCHES.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "system" fn original(_ctx: *mut c_void, _func: *mut c_void, _parms: *mut c_void) {
    ORIGINALS.fetch_add(1, Ordering::SeqCst);
}

fn counts() -> (usize, usize) {
    (
        MATCHES.load(Ordering::SeqCst),
        ORIGINALS.load(Ordering::SeqCst),
    )
}

fn reset_counts() {
    for counter in [&MATCHES, &LAST_PARMS, &ORIGINALS, &OTHER_MATCHES] {
        counter.store(0, Ordering::SeqCst);
    }
}

fn call(function: usize, parms: usize) {
    unsafe { process_event_detour(null(), function as *mut c_void, parms as *mut c_void) }
}

fn engine(
    w: &World,
) -> (
    crate::PluginHost,
    std::sync::Arc<crate::test_support::MockState>,
    Unreal4Engine,
) {
    let (host, state) = mock_host();
    let engine = Unreal4Engine::initialize(&host, w.arena.0).expect("engine");
    (host, state, engine)
}

#[test]
fn failed_detour_install_rolls_the_matcher_back() {
    let _serial = serial();
    let w = world();
    let (host, state, engine) = engine(&w);
    // The mock has no trampoline configured, so the detour is refused.
    let installed = engine.install_process_event_hook(
        &host,
        "UI_BP_Subtitle_C",
        "BPAddSubtitleEvent",
        on_match,
    );
    assert!(!installed);
    assert!(HOOK_STATE.read().unwrap().is_empty());
    assert_eq!(TRAMPOLINE.load(Ordering::SeqCst), 0);
    assert!(state.logged(LogLevel::Warn, "detour install failed"));
}

#[test]
fn matches_prewarmed_and_lazy_functions() {
    let _serial = serial();
    reset_counts();
    let w = world();
    let (host, state, engine) = engine(&w);
    *state.trampoline.lock().unwrap() = Some(original as *const () as usize);

    // Nothing registered yet: the detour just forwards (and tolerates a missing trampoline).
    call(w.ufunction, 0x1000);
    assert_eq!(counts(), (0, 0));

    assert!(engine.install_process_event_hook(
        &host,
        "UI_BP_Subtitle_C",
        "BPAddSubtitleEvent",
        on_match
    ));
    assert!(state.logged(LogLevel::Info, "pre-cached"));
    assert_eq!(
        *state.detours.lock().unwrap(),
        vec![(w.process_event, process_event_detour as *const () as usize)]
    );

    // Pre-warmed matcher: matches the listed UFunction and forwards to the original.
    call(w.ufunction, 0x1234);
    assert_eq!(counts(), (1, 1));
    assert_eq!(LAST_PARMS.load(Ordering::SeqCst), 0x1234);

    // A second matcher reuses the detour; this one only resolves lazily at call time.
    assert!(engine.install_process_event_hook(
        &host,
        "UI_BP_Subtitle_C",
        "LazyEvent",
        on_other_match
    ));
    assert!(state.logged(LogLevel::Info, "not found at startup"));
    assert!(state.logged(LogLevel::Info, "additional ProcessEvent matcher"));
    assert_eq!(state.detours.lock().unwrap().len(), 1);

    call(w.lazy_function, 0);
    call(w.lazy_function, 0);
    assert_eq!(
        OTHER_MATCHES.load(Ordering::SeqCst),
        2,
        "lazy match, then cached"
    );
    assert_eq!(MATCHES.load(Ordering::SeqCst), 1);

    // A function nobody asked for, and an unreadable function pointer, only forward.
    call(w.arena.addr(super::world::OBJECTS_AT + 2 * 0x40), 0);
    call(0x100, 0);
    assert_eq!(MATCHES.load(Ordering::SeqCst), 1);
    assert_eq!(ORIGINALS.load(Ordering::SeqCst), 5);
    let _ = (w.func_ci, w.lazy_ci);
}

#[test]
fn lazy_matcher_requires_the_right_class() {
    let _serial = serial();
    reset_counts();
    let w = world();
    let (host, state, engine) = engine(&w);
    *state.trampoline.lock().unwrap() = Some(original as *const () as usize);

    assert!(engine.install_process_event_hook(&host, "Other_Class", "LazyEvent", on_other_match));
    call(w.lazy_function, 0);
    assert_eq!(OTHER_MATCHES.load(Ordering::SeqCst), 0);

    // A function whose Outer is unreadable cannot be class-matched.
    w.arena.usize(super::world::OBJECTS_AT + 0x1000 + 0x20, 0);
    call(w.lazy_function, 0);
    assert_eq!(OTHER_MATCHES.load(Ordering::SeqCst), 0);
}

#[test]
fn poisoned_matcher_list_still_forwards_to_the_original() {
    let _serial = serial();
    reset_counts();
    TRAMPOLINE.store(original as *const () as usize, Ordering::Release);
    let _ = std::thread::spawn(|| {
        let _guard = HOOK_STATE.write().unwrap();
        panic!("poison the matcher list");
    })
    .join();
    assert!(HOOK_STATE.read().is_err());

    call(0x100, 0);
    assert_eq!(ORIGINALS.load(Ordering::SeqCst), 1);
}
