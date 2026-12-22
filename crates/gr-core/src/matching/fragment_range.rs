use std::ops::Range;

use crate::subtitles_file::{is_noisy_reading_of, normalize};

/// Detection length (in normalized chars) at or above which alignment anywhere
/// in the active entry's unread region is proof enough of a continuation.
/// Shorter fragments additionally require positional evidence.
pub const FREE_ALIGN_MIN_CHARS: usize = 12;

/// Below [`FREE_ALIGN_MIN_CHARS`] a detection carries too little text to prove
/// anything by content alone — `"Ezio!"` normalizes to four chars that occur
/// inside the word `"znaleziona"` — so it must instead prove itself by
/// *position*: it has to land either on the page currently on screen (a
/// re-read) or at the point the reading left off (the next page opening).
/// Anything matching in the middle of already-read text is a coincidence and
/// belongs to whatever new line the scan finds.
///
/// The slack absorbs the drift between where the previous page's capture ended
/// and where the next one really begins — OCR routinely clips a trailing word.
pub const ANCHOR_SLACK_CHARS: usize = 24;

/// Locates an OCR fragment inside an already resolved pack utterance.
///
/// The range uses normalized character offsets, not byte offsets into either
/// input. Case, whitespace and punctuation follow the subtitle lookup rules.
/// Returns `None` for empty text or an alignment below `threshold` (0.0–1.0).
/// A complete reading spans the whole utterance even when lost diacritics keep
/// it from aligning, by the same rules that resolved it to the entry.
/// This does not select a pack entry; callers must resolve that first.
#[must_use]
pub fn subtitle_fragment_range(
    fragment: &str,
    utterance: &str,
    threshold: f64,
) -> Option<Range<usize>> {
    let needle: Vec<char> = normalize(fragment).chars().collect();
    let haystack: Vec<char> = normalize(utterance).chars().collect();
    if needle.is_empty() || haystack.is_empty() {
        return None;
    }
    if needle.len() > haystack.len() {
        // OCR insertions can make a complete reading longer than the entry.
        return (gr_rapidfuzz::distance::indel_normalized_similarity(
            &needle, &haystack, threshold,
        ) >= threshold)
            .then_some(0..haystack.len());
    }
    let alignment = gr_rapidfuzz::fuzz::CachedPartialRatio::new(&needle)
        .containment(&haystack, threshold * 100.0);
    match alignment {
        Some(alignment) => Some(alignment.dest_start..alignment.dest_end),
        None => is_noisy_reading_of(&needle, &haystack, threshold).then_some(0..haystack.len()),
    }
}
