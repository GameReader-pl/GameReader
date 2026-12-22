//! Displayed lines of a `THText`, read from its list of ref-counted `WString`s.

use super::layout::{MAX_TEXT_LINES, MAX_WSTRING_UNITS, TEXT_LINES_SENTINEL, WSTRING_LENGTH};
use super::memory::{read_ptr, read_u32};
use super::std_list;
use crate::PluginHost;

/// The text's non-empty lines joined by `\n`, or `None` when nothing is readable.
///
/// A walk stopped early still yields the lines read before the fault, as the engine's
/// own list size cannot be trusted over what was actually read.
pub(super) fn read_text(host: &PluginHost, text: usize) -> Option<String> {
    let sentinel = read_ptr(host, text + TEXT_LINES_SENTINEL).filter(|&address| address != 0)?;
    let lines: Vec<String> = std_list::walk(host, sentinel, MAX_TEXT_LINES)
        .values
        .into_iter()
        .filter_map(|line| read_wstring(host, line))
        .filter(|line| !line.is_empty())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A `WString`: UTF-16 characters at `chars`, unit count at `chars - 8`.
pub(super) fn read_wstring(host: &PluginHost, chars: usize) -> Option<String> {
    let units = read_u32(host, chars.checked_sub(WSTRING_LENGTH)?)?;
    if units == 0 || units > MAX_WSTRING_UNITS {
        return None;
    }
    let bytes = host.read_bytes(chars, units as usize * 2).ok()?;
    let (pairs, _) = bytes.as_chunks::<2>();
    let utf16: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    Some(String::from_utf16_lossy(&utf16))
}
