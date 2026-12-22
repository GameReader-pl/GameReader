use gr_rapidfuzz::details::pattern_match_vector::ToKey;

use super::index::Index;
use super::noisy_lookup::NoisyHit;
use super::rows::Rows;
use super::starts_with_hit::StartsWithHit;
use super::{normalize, SubtitleEntry, SubtitlesFile};

/// Shortest detection (in normalized chars) for which
/// [`SubtitlesFile::find_starts_with_best`] will try *fuzzy* substring
/// containment. Exact containment applies at any length; the fuzzy alignment
/// does not, because below this length "appears somewhere inside" stops being
/// evidence — a three-character detection is a substring of half the pack — and
/// because the windowed alignment is the scan's only super-linear step.
const MIN_FUZZY_SUBSTRING_CHARS: usize = 12;

impl SubtitlesFile {
    /// Finds the pack entry whose beginning best agrees with the beginning of
    /// `text` — the "starts with" matcher's lookup. The two sides are compared
    /// over their shared leading run (the shorter of the two lengths) via
    /// normalized Indel similarity (rapidfuzz, 0.0–1.0); an entry qualifies at or
    /// above `threshold`. This matches both when the detection carries trailing
    /// content *after* the line (an appended sentence, a speaker suffix, a HOOK
    /// buffer that concatenates lines) and when the detection is a capture
    /// *truncated before* a long line finished rendering — cases that
    /// [`Self::find_by_text_fuzzy_with_score`] rejects on the length gap alone.
    ///
    /// An entry that *contains* the detection is also a candidate and reports
    /// `common = needle_len` — that mode wins over any short entry the tail
    /// might also prefix-match, so a long subtitle split by the game into
    /// multi-line wraps resolves through the tail (see
    /// `starts_with_picks_long_entry_when_only_a_tail_substring_is_detected`)
    /// and not the coincidental short-entry that shares only the opening word.
    /// Containment is checked exactly first (score `1.0`); for OCR-noisy tails
    /// that break byte-identical containment it falls back to a
    /// `partial_ratio` alignment, but **only for detections of at least
    /// `MIN_FUZZY_SUBSTRING_CHARS` normalized chars**. Below that a detection
    /// carries too little signal for "appears somewhere inside" to mean
    /// anything — every long entry sharing a common word would qualify.
    ///
    /// **Cost.** The fuzzy containment fallback is the scan's only
    /// super-linear step — a windowed alignment against every entry at least as
    /// long as the detection — and measured on a 3.8k-entry pack it is ~97 % of
    /// the total. It therefore runs as a **second pass, only when the first
    /// found nothing that accounts for the whole detection** (no entry whose
    /// beginning agrees with all of it, and none that exactly contains it).
    /// That is also the rule semantically: for a strategy named "starts with",
    /// an entry the detection *opens* is better evidence than one that merely
    /// contains it somewhere in the middle, so the second pass genuinely has
    /// nothing to add once the first pass has a full-length hit. What is left
    /// for it is the case it exists for — a word-wrap tail, read with OCR
    /// noise, arriving when no line is already playing.
    ///
    /// When several entries agree, the **longest matching run wins** as the
    /// primary key: a longer agreeing run is the strongest evidence the entry
    /// is the right one. A long capture truncated mid-line therefore keeps the
    /// full line over a short line that shares only its opening word (see the
    /// `starts_with_picks_long_entry_when_detection_is_a_truncation_sharing_only_first_word`
    /// test). Ties then resolve by **higher score** (an exact agreement beats a
    /// noisy one of the same length), then by the entry whose length is
    /// **closest to the detection** — the amount of text captured is the
    /// evidence of how much subtitle is on screen, so a full "Proszę." capture
    /// keeps the short line over the longer "Proszę, ser Roberto…" it also
    /// opens — and finally by lowest index, so the winner is deterministic
    /// regardless of how rayon splits the scan. Text is normalized (case +
    /// whitespace + punctuation) on both sides, identically to the other
    /// lookups.
    ///
    /// A complete line garbled by the recognizer (`Beda` for `Będą...`) also
    /// competes, scored like [`Self::find_by_text_fuzzy_with_score`]. It accounts
    /// for the whole detection, so it beats a short entry sharing its opening.
    /// Whatever part of an entry agrees has to agree word by word: similarity
    /// alone would take "Były trzy czipy" for the opening of "Były cztery czipy".
    pub fn find_starts_with_best(
        &self,
        text: &str,
        threshold: f64,
    ) -> Option<(f64, &SubtitleEntry)> {
        let needle = normalize(text);
        if needle.is_empty() {
            return None;
        }
        let needle_chars: Box<[char]> = needle.chars().collect();
        self.find_starts_with_best_chars(&needle_chars, threshold)
    }

    /// Like [`Self::find_starts_with_best`] but skips the `normalize` +
    /// `chars().collect()` step on the assumption the caller has already done
    /// it (and may want to reuse the same canonicalized slice elsewhere on
    /// the per-detection path). Behaviour is identical for any input that
    /// equals `normalize(text)`.
    pub fn find_starts_with_best_chars(
        &self,
        needle_chars: &[char],
        threshold: f64,
    ) -> Option<(f64, &SubtitleEntry)> {
        if needle_chars.is_empty() {
            return None;
        }

        let (score, index) = match &self.index {
            Index::Compact(alphabet, rows) => rows.starts_with(
                &alphabet.encode(needle_chars.iter().copied()),
                needle_chars,
                alphabet.code(' '),
                |code| alphabet.decode(code),
                threshold,
                || rows.noisy_lookup(alphabet, needle_chars, threshold),
            ),
            Index::Unicode(rows) => rows.starts_with(
                needle_chars,
                needle_chars,
                ' ',
                |ch| ch,
                threshold,
                || rows.noisy_lookup(needle_chars, threshold),
            ),
        }?;
        Some((score, &self.entries[index]))
    }
}

impl<T: Copy + Ord + Sync + Send + ToKey> Rows<T> {
    fn starts_with(
        &self,
        needle: &[T],
        reading: &[char],
        space: T,
        decode: impl Fn(T) -> char + Sync,
        threshold: f64,
        noisy: impl FnOnce() -> Option<NoisyHit>,
    ) -> Option<(f64, usize)> {
        // A whole exact line has maximal common length, score 1 and zero length gap.
        // On punctuation ties StartsWith takes the first original pack index.
        if let Some(index) = self.exact_group(needle).next() {
            return Some((1.0, index));
        }
        let cheap = better(
            self.starts_with_cheap_pass(needle, reading, space, &decode, threshold),
            noisy().map(|hit| self.whole_line_hit(needle, hit)),
        );
        if cheap.is_some_and(|best| best.common == needle.len())
            || needle.len() < MIN_FUZZY_SUBSTRING_CHARS
        {
            return cheap.map(|hit| (hit.score, hit.index));
        }
        let fuzzy = self.starts_with_fuzzy_pass(needle, reading, &decode, threshold);
        better(cheap, fuzzy).map(|hit| (hit.score, hit.index))
    }

    /// A garbled reading of one complete line, ranked by the same rules as an
    /// entry whose beginning agrees with the detection.
    fn whole_line_hit(&self, needle: &[T], hit: NoisyHit) -> StartsWithHit {
        let line = self.get(hit.row);
        StartsWithHit {
            common: needle.len().min(line.len()),
            score: hit.score,
            len_diff: needle.len().abs_diff(line.len()),
            index: self
                .exact_group(line)
                .next()
                .unwrap_or_else(|| self.original(hit.row)),
        }
    }
}

fn better(a: Option<StartsWithHit>, b: Option<StartsWithHit>) -> Option<StartsWithHit> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.beats(&a) { b } else { a }),
        (hit, None) | (None, hit) => hit,
    }
}
