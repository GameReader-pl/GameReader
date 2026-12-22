use std::sync::OnceLock;

use gr_hook_plugins_core::game_engines::unity_mono::MonoObject;
use gr_hook_plugins_core::text_renderers::unity_rich_text;

use crate::plugin::HOST;

/// Field offsets on the Dialogue System objects, resolved at install.
#[derive(Clone, Copy)]
pub(super) struct Offsets {
    /// `Subtitle.formattedText`.
    pub formatted_text: usize,
    /// `FormattedText.<text>k__BackingField` (the `text` property).
    pub text: usize,
}

pub(super) static OFFSETS: OnceLock<Offsets> = OnceLock::new();

/// Emit `subtitle.formattedText.text`, the parsed line about to be shown. Every call emits;
/// sequencer-only and conversation-start entries carry no text and are skipped.
///
/// # Safety
///
/// `subtitle` must be the live `Subtitle` argument of the hooked call.
pub(super) unsafe fn emit_line(subtitle: usize) {
    let (Some(host), Some(offsets)) = (HOST.get(), OFFSETS.get()) else {
        return;
    };
    // SAFETY: guaranteed by the caller; the offsets are the reference fields named above.
    let raw = MonoObject::from_address(subtitle).and_then(|subtitle| unsafe {
        subtitle
            .field_object(offsets.formatted_text)?
            .field_string(offsets.text)
    });
    let Some(raw) = raw else {
        return;
    };
    let text = unity_rich_text::to_plain(&raw);
    if !text.is_empty() {
        host.emit_subtitle(&text, 1.0);
    }
}
