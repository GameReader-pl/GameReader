use gr_core::{subtitle_fragment_range, FREE_ALIGN_MIN_CHARS};

use super::{short_reading::repeated_glyphs, TrackedLine};
use crate::text_similarity::{is_prefix_extension_chars, similarity_gte_chars};
use crate::types::OcrTextLine;

pub(super) fn claim(
    lines: &[TrackedLine],
    incoming: &OcrTextLine,
    lower_chars: &[char],
    claimed: &[bool],
    reserved: &[Option<usize>],
    threshold: f64,
) -> Option<usize> {
    let lower = incoming.text.as_str();
    let mut best: Option<(usize, usize, bool)> = None;
    for (idx, tracked) in lines.iter().enumerate() {
        if claimed[idx] || reserved[idx].is_some() {
            continue;
        }
        let same = similarity_gte_chars(&tracked.text_lower_chars, lower_chars, threshold)
            || is_prefix_extension_chars(&tracked.text_lower_chars, lower_chars, threshold);
        // Short greetings need more than a shared prefix to inherit history.
        // Retain short readings only at comparable lengths; substantial
        // clipping needs the same minimum evidence as session continuations.
        let previous_reading_matches = !same
            && tracked.missing == 0
            && comparable_lengths(tracked.text_lower_chars.len(), lower_chars.len(), threshold)
            && similarity_gte_chars(&tracked.previous_text_lower_chars, lower_chars, threshold);
        let repeated =
            !same && tracked.missing == 0 && repeated_glyphs(&tracked.line, incoming, threshold);
        let recovered = !same
            && (repeated || previous_reading_matches || {
                let previous_letters = tracked
                    .text_lower_chars
                    .iter()
                    .filter(|c| c.is_alphanumeric())
                    .count();
                let current_letters = lower_chars.iter().filter(|c| c.is_alphanumeric()).count();
                let comparable_length =
                    comparable_lengths(previous_letters, current_letters, threshold);
                let aligns = |fragment, utterance| {
                    subtitle_fragment_range(fragment, utterance, threshold).is_some_and(|range| {
                        range.len() >= FREE_ALIGN_MIN_CHARS
                            || (comparable_length && range.start == 0)
                    })
                };
                aligns(lower, &tracked.text_lower) || aligns(&tracked.text_lower, lower)
            });
        if !same && !recovered {
            continue;
        }
        // Exact matches were reserved across the whole frame by the caller.
        // Among fuzzy claims prefer a line that was most recently visible.
        let freshness = usize::from(tracked.missing);
        if best.is_none_or(|(_, best_missing, _)| freshness < best_missing) {
            best = Some((idx, freshness, recovered));
            if freshness == 0 {
                break;
            }
        }
    }
    let (idx, _, recovered) = best?;
    if recovered {
        tracing::trace!(
            previous = %lines[idx].line.text,
            reading = %lower,
            missing_frames = lines[idx].missing,
            "OCR line identity retained after a partial or noisy reading"
        );
    }
    Some(idx)
}

fn comparable_lengths(previous: usize, current: usize, threshold: f64) -> bool {
    2.0 * previous.min(current) as f64 >= threshold * (previous + current) as f64
}
