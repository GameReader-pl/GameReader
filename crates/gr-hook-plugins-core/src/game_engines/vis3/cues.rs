//! Text of one decoded movie subtitle record, copied out of the player's ring slot.

use super::ass;
use super::layout::{
    MAX_CUE_BYTES, MAX_CUE_RECTS, RECORD_RECTS, RECORD_RECT_COUNT, RECT_ASS, RECT_TEXT,
};
use super::memory::{read_c_bytes, read_ptr, read_u32};
use crate::PluginHost;

pub(super) const UNREADABLE: &str = "unreadable movie player memory";

/// One string per non-empty rectangle, in the engine's rectangle order. Plain text wins
/// over the ASS event, as in the player's renderer.
pub(super) fn read_cues(host: &PluginHost, record: usize) -> Result<Vec<String>, &'static str> {
    let count = read_u32(host, record + RECORD_RECT_COUNT).ok_or(UNREADABLE)?;
    if count > MAX_CUE_RECTS {
        return Err("oversized movie rectangle array");
    }
    let rects = read_ptr(host, record + RECORD_RECTS).ok_or(UNREADABLE)?;
    let mut cues = Vec::new();
    for index in 0..count as usize {
        let rect = read_ptr(host, rects + index * 4).ok_or(UNREADABLE)?;
        let plain = read_ptr(host, rect + RECT_TEXT).ok_or(UNREADABLE)?;
        let ass_event = read_ptr(host, rect + RECT_ASS).ok_or(UNREADABLE)?;
        let text = if plain != 0 {
            Some(read_cue_string(host, plain)?)
        } else if ass_event != 0 {
            ass::to_plain(&read_cue_string(host, ass_event)?)
        } else {
            None
        };
        cues.extend(text.filter(|text| !text.is_empty()));
    }
    Ok(cues)
}

fn read_cue_string(host: &PluginHost, addr: usize) -> Result<String, &'static str> {
    let bytes =
        read_c_bytes(host, addr, MAX_CUE_BYTES).ok_or("unterminated or unreadable movie cue")?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
