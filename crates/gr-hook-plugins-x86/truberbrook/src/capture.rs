use std::sync::OnceLock;

use gr_hook_plugins_core::game_engines::unity_mono::{MonoObject, MonoStaticField};
use gr_hook_plugins_core::text_renderers::unity_rich_text;

use crate::plugin::HOST;

/// `AGGui.dialogText`, the label every dialogue line is written into. The game reassigns it
/// in each scene's `AGGui.Start`, so it is read per call instead of cached.
pub(super) static DIALOG_TEXT: OnceLock<MonoStaticField> = OnceLock::new();

/// Emit `value` when `label` is the dialogue label. Every write emits, repeats included;
/// the empty string the game clears the label with is skipped.
///
/// # Safety
///
/// Call from the `Text.set_text` detour, with its live receiver and argument.
pub(super) unsafe fn emit_if_dialogue(label: usize, value: usize) {
    let (Some(host), Some(dialog_text)) = (HOST.get(), DIALOG_TEXT.get()) else {
        return;
    };
    // SAFETY: a game (managed) thread inside the detour; the field holds a `Text` reference.
    let is_dialogue =
        unsafe { dialog_text.read_object() }.is_some_and(|dialog| dialog.address() == label);
    if !is_dialogue {
        return;
    }
    // SAFETY: `value` is the setter's `string` argument.
    let Some(raw) = MonoObject::from_address(value).and_then(|value| unsafe { value.as_string() })
    else {
        return;
    };
    let text = unity_rich_text::to_plain(&raw);
    if !text.is_empty() {
        host.emit_subtitle(&text, 1.0);
    }
}
