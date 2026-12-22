//! Assembly fragments shared by the naked shims.

/// Save every integer register, the flags and the x87/SSE state, leaving ESP 16-byte
/// aligned. Custom-ABI callers of the hooked engine code may keep live values in any
/// register across the call, so Rust must not disturb a single one.
macro_rules! save_state {
    () => {
        "pushfd\n pushad\n mov ebp, esp\n sub esp, 512\n and esp, -16\n fxsave [esp]\n"
    };
}

/// Undo [`save_state!`]. ESP must be back where `save_state!` left it.
macro_rules! restore_state {
    () => {
        "fxrstor [esp]\n mov esp, ebp\n popad\n popfd\n"
    };
}

/// Wait until the trampoline slot named by the `{slot}` operand is published.
/// The detour is live before `install_detour` returns its trampoline.
macro_rules! await_trampoline {
    () => {
        "2:\n cmp dword ptr [{slot}], 0\n jne 3f\n pause\n jmp 2b\n 3:\n"
    };
}

pub(super) use {await_trampoline, restore_state, save_state};
