use std::panic::{catch_unwind, AssertUnwindSafe};

use gr_hook_abi::HookError;
use gr_hook_plugins_core::game_engines::unity_mono::MonoRuntime;
use gr_hook_plugins_core::TrampolineSlot;

use crate::capture::{emit_if_dialogue, DIALOG_TEXT};
use crate::plugin::HOST;

/// `UnityEngine.UI.Text.set_text(string value)` — the `text` property setter.
type SetTextFn = unsafe extern "C" fn(usize, usize);

static ORIGINAL: TrampolineSlot = TrampolineSlot::new();

unsafe extern "C" fn on_set_text(label: usize, value: usize) {
    // Game callbacks must never unwind across the detour boundary.
    // SAFETY: this is the setter's own receiver and argument.
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        emit_if_dialogue(label, value)
    }));
    // SAFETY: the trampoline continues the same managed method.
    let original: SetTextFn = unsafe { core::mem::transmute::<usize, SetTextFn>(ORIGINAL.get()) };
    unsafe { original(label, value) }
}

pub(super) fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let mono = MonoRuntime::attach()?;
    let dialog_text = mono
        .class("Assembly-CSharp", "", "AGGui")?
        .static_field("dialogText")?;
    let target = mono
        .class("UnityEngine.UI", "UnityEngine.UI", "Text")?
        .instance_method_code("set_text", 1)?;
    let _ = DIALOG_TEXT.set(dialog_text);

    ORIGINAL.set(host.install_detour(target, on_set_text as *const () as usize)?);
    host.info(&format!(
        "Trüberbrook: UnityEngine.UI.Text.set_text hooked at {target:#x} ({}), \
         filtered to AGGui.dialogText",
        mono.module()
    ));
    Ok(())
}
