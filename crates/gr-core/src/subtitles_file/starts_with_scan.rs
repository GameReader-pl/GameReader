use std::ops::Range;

use gr_rapidfuzz::details::pattern_match_vector::ToKey;
use gr_rapidfuzz::distance::CachedIndel;
use gr_rapidfuzz::fuzz::CachedPartialRatio;
use rayon::prelude::*;

use super::rows::Rows;
use super::starts_with_hit::StartsWithHit;
use super::word_check::{is_cut_in_the_last_word, opens_the_same, says_the_same};

/// Shortest agreeing run (in normalized chars) that counts as evidence on its
/// own, when detection and entry are not simply the same short line.
///
/// A few agreeing characters are a coincidence, not a match, and the
/// coincidence bites from both directions: `"Ezio!"` normalizes to four chars
/// that occur inside the ordinary Polish word `"znaleziona"`, firing
/// containment on a 118-char line it has nothing to do with, while a
/// one-character pack entry like `"E?"` prefix-matches *any* detection starting
/// with `e`. Below this floor an entry therefore only qualifies when the
/// detection **is** that line — same normalized text on both sides ("Ale.",
/// "Tak.", "Nie.") — rather than a fragment of it or it a fragment of the
/// detection.
const MIN_PARTIAL_MATCH_CHARS: usize = 8;

impl<T: Copy + Ord + Sync + Send + ToKey> Rows<T> {
    /// Fuzzy containment only runs when the cheap pass could not explain the full reading.
    pub(super) fn starts_with_fuzzy_pass(
        &self,
        needle: &[T],
        reading: &[char],
        decode: &(impl Fn(T) -> char + Sync),
        threshold: f64,
    ) -> Option<StartsWithHit> {
        let cutoff = threshold * 100.0;
        let scorer = CachedPartialRatio::new(needle);
        self.band(needle.len(), usize::MAX)
            .into_par_iter()
            .filter_map(|row| {
                let entry = self.get(row);
                let alignment = scorer.containment(entry, cutoff)?;
                let score = alignment.score / 100.0;
                if score < threshold {
                    return None;
                }
                let line: Vec<char> = entry.iter().map(|&symbol| decode(symbol)).collect();
                let words = whole_words(&line, alignment.dest_start..alignment.dest_end);
                says_the_same(reading, words).then(|| StartsWithHit {
                    common: needle.len(),
                    score,
                    len_diff: entry.len() - needle.len(),
                    index: self.original(row),
                })
            })
            .reduce_with(|a, b| if b.beats(&a) { b } else { a })
    }

    /// Prefix agreement plus exact containment.
    pub(super) fn starts_with_cheap_pass(
        &self,
        needle: &[T],
        reading: &[char],
        space: T,
        decode: &(impl Fn(T) -> char + Sync),
        threshold: f64,
    ) -> Option<StartsWithHit> {
        let needle_len = needle.len();
        let scorer = CachedIndel::new(needle);
        let min_len = needle_len.min(MIN_PARTIAL_MATCH_CHARS);
        let max_len = if needle_len < MIN_PARTIAL_MATCH_CHARS {
            needle_len
        } else {
            usize::MAX
        };
        self.band(min_len, max_len)
            .into_par_iter()
            .map_init(
                || None::<CachedIndel<T>>,
                |shorter, row| {
                    let entry_chars = self.get(row);
                    let entry_len = entry_chars.len();
                    let common = entry_len.min(needle_len);
                    // An exact word-wrap tail accounts for the entire detection.
                    // Otherwise compare just the shared prefix. Noisy tails get
                    // a separate pass if no full-length hit survives.
                    let score = if needle_len <= entry_len
                        && contains_on_word_boundaries(entry_chars, needle, space)
                    {
                        1.0
                    } else {
                        // Each chunk can reuse the truncated pattern until it
                        // crosses into another length band.
                        let pattern = if common == needle_len {
                            &scorer
                        } else {
                            match shorter {
                                Some(pattern) if pattern.source().len() == common => pattern,
                                _ => shorter.insert(CachedIndel::new(&needle[..common])),
                            }
                        };
                        let score =
                            pattern.normalized_similarity(&entry_chars[..common], threshold);
                        if score < threshold {
                            return None;
                        }
                        let line: Vec<char> =
                            entry_chars.iter().map(|&symbol| decode(symbol)).collect();
                        if !opens_the_same(reading, &line)
                            && !is_cut_in_the_last_word(reading, &line)
                        {
                            return None;
                        }
                        score
                    };
                    Some(StartsWithHit {
                        common,
                        score,
                        len_diff: entry_len.abs_diff(needle_len),
                        index: self.original(row),
                    })
                },
            )
            .flatten_iter()
            .reduce_with(|a, b| if b.beats(&a) { b } else { a })
    }
}

/// The words of `line` that `range` covers for the most part. An alignment may
/// end a letter or two short of a word, or reach a little into the next one.
fn whole_words(line: &[char], range: Range<usize>) -> &[char] {
    let mut start = 0;
    let mut covered: Option<Range<usize>> = None;
    for word in line.split(|&ch| ch == ' ') {
        let end = start + word.len();
        let overlap = range.end.min(end).saturating_sub(range.start.max(start));
        if 2 * overlap > word.len() {
            covered = Some(covered.map_or(start, |words| words.start)..end);
        }
        start = end + 1;
    }
    covered.map_or(&[], |words| &line[words])
}

/// Whether `needle` occurs in `entry` as whole words (both already normalized,
/// so words are separated by single spaces).
///
/// An occurrence at the very start of the entry is a plain prefix and may stop
/// mid-word: that is a capture truncated while the line is still rendering. An
/// occurrence further in has to start and end on word boundaries, because a
/// game wraps a subtitle between words. Without that, a short on-screen label
/// such as "kontynuuj" is found inside "kontynuujesz" in the middle of an
/// unrelated long line and claims it with a perfect score.
fn contains_on_word_boundaries<T: Eq>(entry: &[T], needle: &[T], space: T) -> bool {
    entry
        .windows(needle.len())
        .enumerate()
        .any(|(start, window)| {
            if window != needle {
                return false;
            }
            let end = start + needle.len();
            start == 0 || (entry[start - 1] == space && (end == entry.len() || entry[end] == space))
        })
}
