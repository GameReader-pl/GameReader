//! Movie subtitles: producer on `SDL_LockMutex`, consumer on the display selector.
//!
//! Neither site is a standard call: the selector takes the player in EAX, and the
//! producer's state lives in the decoder's EDI/ESI at the mutex call. Both shims save
//! every register, the flags and FP/SIMD state around the Rust callbacks.

use core::arch::naked_asm;
use core::cell::Cell;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::asm::{await_trampoline, restore_state, save_state};
use super::guard;
use crate::TrampolineSlot;

pub(super) static SELECTOR: TrampolineSlot = TrampolineSlot::new();
pub(super) static LOCK_MUTEX: TrampolineSlot = TrampolineSlot::new();
/// Return address of the decoder publication's `SDL_LockMutex` call.
static PUBLISH_RETURN: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The packet the selector on this thread took at entry, emitted after it returns.
    static DISPLAYED: Cell<Option<Vec<String>>> = const { Cell::new(None) };
}

pub(super) fn set_publish_return(address: usize) {
    PUBLISH_RETURN.store(address, Ordering::Release);
}

/// `SDL_LockMutex` (cdecl, one argument). Every caller passes straight through except
/// the decoder publication, whose finished record is copied before the queued count is
/// published. The original call then proceeds with the untouched stack.
#[unsafe(naked)]
pub(super) unsafe extern "C" fn lock_mutex_shim() {
    naked_asm!(
        "push eax",
        "mov eax, dword ptr [{publish}]",
        "cmp eax, dword ptr [esp + 4]",
        "pop eax",
        "jne 4f",
        save_state!(),
        "push esi",
        "push edi",
        "call {on_publish}",
        "add esp, 8",
        restore_state!(),
        "4:",
        await_trampoline!(),
        "jmp dword ptr [{slot}]",
        publish = sym PUBLISH_RETURN,
        on_publish = sym on_publish,
        slot = sym LOCK_MUTEX,
    )
}

/// Display selector (EAX = player, no stack arguments, no result): take the packet due
/// now on entry, call the original, emit after it returns.
#[unsafe(naked)]
pub(super) unsafe extern "C" fn selector_shim() {
    naked_asm!(
        save_state!(),
        "push eax",
        "call {on_enter}",
        "add esp, 4",
        restore_state!(),
        await_trampoline!(),
        "call dword ptr [{slot}]",
        save_state!(),
        "call {on_leave}",
        restore_state!(),
        "ret",
        on_enter = sym on_selector_enter,
        on_leave = sym on_selector_leave,
        slot = sym SELECTOR,
    )
}

extern "C" fn on_publish(player: usize, record: usize) {
    guard(|capture| capture.publish_movie(player, record));
}

extern "C" fn on_selector_enter(player: usize) {
    guard(|capture| DISPLAYED.set(capture.take_movie(player)));
}

extern "C" fn on_selector_leave() {
    if let Some(packet) = DISPLAYED.take() {
        guard(|capture| capture.emit_movie(packet));
    }
}
