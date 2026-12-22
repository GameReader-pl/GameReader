//! In-game speech: foreground show, background creation, and later owner updates.
//!
//! The three engine functions are plain `thiscall`, so their detours are Rust functions
//! with the same signature; only the constructor needs a naked router to read its caller.

use core::arch::naked_asm;
use core::cell::Cell;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::asm::await_trampoline;
use super::{guard, CAPTURE};
use crate::TrampolineSlot;

type ShowFn = unsafe extern "thiscall" fn(usize, usize, usize, usize, usize, usize) -> u64;
type UpdateFn = unsafe extern "thiscall" fn(usize) -> u64;
type ConstructFn = unsafe extern "thiscall" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> u64;

pub(super) static SHOW: TrampolineSlot = TrampolineSlot::new();
pub(super) static UPDATE: TrampolineSlot = TrampolineSlot::new();
pub(super) static CONSTRUCT: TrampolineSlot = TrampolineSlot::new();
/// Return address of the background creator's constructor call.
pub(super) static BACKGROUND_RETURN: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Show calls in progress on this thread. Native call-chain ownership only — never a
    /// cache of text or objects: rebuilds inside a show belong to that show's event.
    static SHOW_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Show-text detour: ECX = game, five stack arguments; the result is passed through.
pub(super) unsafe extern "thiscall" fn on_show(
    game: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
) -> u64 {
    SHOW_DEPTH.set(SHOW_DEPTH.get() + 1);
    // SAFETY: the trampoline continues the same `thiscall` function with its arguments.
    let result = unsafe {
        let original: ShowFn = core::mem::transmute::<usize, ShowFn>(SHOW.get());
        original(game, a, b, c, d, e)
    };
    guard(|capture| capture.on_show_returned(game));
    SHOW_DEPTH.set(SHOW_DEPTH.get() - 1);
    result
}

/// Line-rebuild detour: ECX = text. Outside a show, a rebuild of a speech-owned text is a
/// later commit to that text (e.g. the next sentence) and is emitted after it completes.
pub(super) unsafe extern "thiscall" fn on_update(text: usize) -> u64 {
    let owned = SHOW_DEPTH.get() == 0
        && CAPTURE
            .get()
            .is_some_and(|capture| capture.speech_owner(text).is_some());
    // SAFETY: the trampoline continues the same `thiscall` function.
    let result = unsafe { core::mem::transmute::<usize, UpdateFn>(UPDATE.get())(text) };
    if owned {
        guard(|capture| capture.emit_text(text));
    }
    result
}

/// Constructor entry: background-creator calls go to [`on_background_construct`]; every
/// other caller (foreground, owned by the show hook, and linked UI) continues untouched.
#[unsafe(naked)]
pub(super) unsafe extern "C" fn construct_router() {
    naked_asm!(
        "push eax",
        "mov eax, dword ptr [{background}]",
        "cmp eax, dword ptr [esp + 4]",
        "pop eax",
        "je {capture}",
        await_trampoline!(),
        "jmp dword ptr [{slot}]",
        background = sym BACKGROUND_RETURN,
        capture = sym on_background_construct,
        slot = sym CONSTRUCT,
    )
}

/// Background constructor: ECX = new text, nine stack arguments. Its creator appends the
/// finished text to the background list after this returns.
unsafe extern "thiscall" fn on_background_construct(
    text: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
    g: usize,
    h: usize,
    i: usize,
) -> u64 {
    // SAFETY: the trampoline continues the same `thiscall` constructor.
    let result = unsafe {
        let original: ConstructFn = core::mem::transmute::<usize, ConstructFn>(CONSTRUCT.get());
        original(text, a, b, c, d, e, f, g, h, i)
    };
    guard(|capture| capture.emit_text(text));
    result
}

pub(super) fn set_background_return(address: usize) {
    BACKGROUND_RETURN.store(address, Ordering::Release);
}
