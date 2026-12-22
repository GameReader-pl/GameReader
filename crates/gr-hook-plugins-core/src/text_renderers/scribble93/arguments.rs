use super::markup::strip_markup;
use super::memory::{read_u32, read_usize, valid_pointer};
use super::string::resolve_string;
use crate::PluginHost;

/// Text decoded from one Scribble call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScribbleText {
    /// The string exactly as passed to Scribble, markup included.
    pub raw: String,
    /// `raw` with markup removed; never empty.
    pub text: String,
}

/// Variant type tag for a string value.
const VARIANT_STRING: u32 = 1;

/// Decodes the first argument of a Scribble call from its `count` and `raw_args` array
/// pointer. Returns `None` for invalid pointers, non-string first arguments, or text that
/// is empty once markup is stripped.
pub fn read_text(host: &PluginHost, count: i32, raw_args: usize) -> Option<ScribbleText> {
    if !(1..=32).contains(&count) || !valid_pointer(raw_args) {
        return None;
    }
    let record = read_usize(host, raw_args).filter(|&p| valid_pointer(p))?;
    if read_u32(host, record + 0x0c) != Some(VARIANT_STRING) {
        return None;
    }
    let raw = read_usize(host, record).and_then(|p| resolve_string(host, p))?;
    let text = strip_markup(&raw);
    (!text.is_empty()).then_some(ScribbleText { raw, text })
}
