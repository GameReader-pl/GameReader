use std::panic::{catch_unwind, AssertUnwindSafe};

use gr_hook_abi::HookError;
use gr_hook_plugins_core::game_engines::unity_mono::MonoRuntime;
use gr_hook_plugins_core::TrampolineSlot;

use crate::capture::{emit_line, TEXT_OFFSET};
use crate::plugin::HOST;

const IMAGE: &str = "Assembly-CSharp";
const NAMESPACE: &str = "CrazyBunch.Larry";

/// `SubtitleSystem.throwDisplaySubtitlesEvent(string id, SubtitleTextData data)`: raised once
/// per subtitle put on screen. Answer-menu text is looked up elsewhere and never passes here.
type DisplayFn = unsafe extern "C" fn(usize, usize, usize);

static ORIGINAL: TrampolineSlot = TrampolineSlot::new();

unsafe extern "C" fn on_throw_display_subtitles(system: usize, id: usize, data: usize) {
    // Game callbacks must never unwind across the detour boundary.
    // SAFETY: `data` is the call's live `SubtitleTextData` argument.
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe { emit_line(data) }));
    // SAFETY: the trampoline continues the same managed method.
    let original: DisplayFn = unsafe { core::mem::transmute::<usize, DisplayFn>(ORIGINAL.get()) };
    unsafe { original(system, id, data) }
}

pub(super) fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let mono = MonoRuntime::attach()?;
    let text_offset = mono
        .class(IMAGE, NAMESPACE, "SubtitleTextData")?
        .field_offset("Text")?;
    let target = mono
        .class(IMAGE, NAMESPACE, "SubtitleSystem")?
        .instance_method_code("throwDisplaySubtitlesEvent", 2)?;
    let _ = TEXT_OFFSET.set(text_offset);

    ORIGINAL.set(host.install_detour(target, on_throw_display_subtitles as *const () as usize)?);
    host.info(&format!(
        "Wet Dreams Don't Dry: SubtitleSystem.throwDisplaySubtitlesEvent hooked at {target:#x} \
         ({}, Text at +{text_offset:#x})",
        mono.module()
    ));
    Ok(())
}
