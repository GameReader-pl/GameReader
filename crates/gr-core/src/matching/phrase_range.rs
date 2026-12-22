use std::ops::Range;

use crate::subtitles_file::normalize;

/// Locates an exact whole-word phrase within a normalized character window.
///
/// Case, whitespace and punctuation follow subtitle lookup normalization.
/// Offsets are normalized characters, not input bytes, and the returned range
/// remains relative to the complete utterance. Both ends must lie on word
/// boundaries in that utterance, even when a window clips through a word.
/// The upper bound is clamped to the normalized utterance length. Returns
/// `None` for empty text, an invalid window, or no complete phrase occurrence.
#[must_use]
pub fn subtitle_phrase_range_in(
    phrase: &str,
    utterance: &str,
    window: Range<usize>,
) -> Option<Range<usize>> {
    let needle: Vec<char> = normalize(phrase).chars().collect();
    let text: Vec<char> = normalize(utterance).chars().collect();
    let haystack = text.get(window.start..window.end.min(text.len()))?;
    if needle.is_empty() {
        return None;
    }
    haystack
        .windows(needle.len())
        .enumerate()
        .find_map(|(offset, candidate)| {
            let start = window.start + offset;
            let end = start + needle.len();
            (candidate == needle
                && (start == 0 || text[start - 1] == ' ')
                && (end == text.len() || text[end] == ' '))
                .then_some(start..end)
        })
}

#[cfg(test)]
mod tests;
