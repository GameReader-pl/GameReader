use std::panic::{catch_unwind, AssertUnwindSafe};

use gr_hook_abi::HookError;
use gr_hook_plugins_core::game_engines::unity_mono::MonoRuntime;
use gr_hook_plugins_core::TrampolineSlot;

use crate::capture::{emit_line, Offsets, OFFSETS};
use crate::plugin::HOST;

/// PixelCrushers Dialogue System ships in the first-pass assembly.
const IMAGE: &str = "Assembly-CSharp-firstpass";
const NAMESPACE: &str = "PixelCrushers.DialogueSystem";

/// `ConversationView.StartSubtitle(Subtitle, bool isPCResponseMenuNext, bool
/// isPCAutoResponseNext)`. The `bool`s are forwarded as whole registers.
type StartSubtitleFn = unsafe extern "C" fn(usize, usize, usize, usize);

static ORIGINAL: TrampolineSlot = TrampolineSlot::new();

unsafe extern "C" fn on_start_subtitle(
    view: usize,
    subtitle: usize,
    menu_next: usize,
    auto_next: usize,
) {
    // Game callbacks must never unwind across the detour boundary.
    // SAFETY: `subtitle` is the call's live `Subtitle` argument.
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe { emit_line(subtitle) }));
    // SAFETY: the trampoline continues the same managed method.
    let original: StartSubtitleFn =
        unsafe { core::mem::transmute::<usize, StartSubtitleFn>(ORIGINAL.get()) };
    unsafe { original(view, subtitle, menu_next, auto_next) }
}

pub(super) fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let mono = MonoRuntime::attach()?;
    let offsets = Offsets {
        formatted_text: mono
            .class(IMAGE, NAMESPACE, "Subtitle")?
            .field_offset("formattedText")?,
        text: mono
            .class(IMAGE, NAMESPACE, "FormattedText")?
            .field_offset("<text>k__BackingField")?,
    };
    let target = mono
        .class(IMAGE, NAMESPACE, "ConversationView")?
        .instance_method_code("StartSubtitle", 3)?;
    let _ = OFFSETS.set(offsets);

    ORIGINAL.set(host.install_detour(target, on_start_subtitle as *const () as usize)?);
    host.info(&format!(
        "Forever Ago: ConversationView.StartSubtitle hooked at {target:#x} ({})",
        mono.module()
    ));
    Ok(())
}
