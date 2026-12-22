use std::sync::OnceLock;

use gr_hook_plugins_core::game_engines::unity_mono::MonoObject;
use gr_hook_plugins_core::text_renderers::unity_rich_text;

use crate::plugin::HOST;

/// Offset of `SubtitleTextData.Text`, resolved at install.
pub(super) static TEXT_OFFSET: OnceLock<usize> = OnceLock::new();

/// Emit `data.Text`, the line the game is about to render. Every call emits: repeats are
/// lines the player saw again. Lines that are empty once markup is removed are skipped.
///
/// # Safety
///
/// `data` must be the live `SubtitleTextData` argument of the hooked call.
pub(super) unsafe fn emit_line(data: usize) {
    let (Some(host), Some(&offset)) = (HOST.get(), TEXT_OFFSET.get()) else {
        return;
    };
    // SAFETY: guaranteed by the caller; `offset` is the `string Text` field.
    let Some(raw) =
        MonoObject::from_address(data).and_then(|data| unsafe { data.field_string(offset) })
    else {
        return;
    };
    let text = unity_rich_text::to_plain(&raw);
    if !text.is_empty() {
        host.emit_subtitle(&text, 1.0);
    }
}
