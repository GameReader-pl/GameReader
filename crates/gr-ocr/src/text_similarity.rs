//! Shared text-similarity helper used by the Stage-7 FSM debounce and the
//! Stage-8 emission gate, so the two stages compare strings with one identical
//! definition and can never drift apart.

/// Normalized Indel similarity in the range `0.0..=1.0`, via `gr-rapidfuzz`.
/// Empty inputs are handled explicitly (two empties are identical, an empty vs
/// a non-empty are maximally different).
#[cfg(test)]
pub(crate) fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return if a == b { 1.0 } else { 0.0 };
    }
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    gr_rapidfuzz::distance::indel_normalized_similarity(&a_chars, &b_chars, 0.0)
}

pub(crate) fn similarity_gte(a: &str, b: &str, threshold: f64) -> bool {
    if a.is_empty() || b.is_empty() {
        return (if a == b { 1.0 } else { 0.0 }) >= threshold;
    }
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    similarity_gte_chars(&a_chars, &b_chars, threshold)
}

/// Same definition as [`similarity_gte`] but takes pre-collected `char` slices
/// so a caller that already keeps a `Vec<char>` alongside its `String`
/// (e.g. the line tracker's per-line cache) can skip the per-compare
/// `chars().collect()` re-allocation. `gr-rapidfuzz`'s
/// `indel_normalized_similarity` is generic over `&[T]` with `T: Copy +
/// PartialEq + ToKey`, so `&[char]` drops straight in.
pub(crate) fn similarity_gte_chars(a: &[char], b: &[char], threshold: f64) -> bool {
    if a.is_empty() || b.is_empty() {
        return (if a == b { 1.0 } else { 0.0 }) >= threshold;
    }
    gr_rapidfuzz::distance::indel_normalized_similarity(a, b, threshold) >= threshold
}

/// `true` when `a` and `b` are the **same** line rather than merely a similar
/// one: equal once case and whitespace runs are folded. Punctuation is
/// significant.
///
/// This is the "same line" test to use **across an absence**. The fuzzy
/// [`similarity_gte`] tolerance exists for repeated reads of the same rendered
/// pixels, where a dropped diacritic or a misread glyph must not replay the
/// clip. Once a line has left the screen the next text is a *fresh render*, so
/// that argument no longer holds — and two consecutive subtitles can differ
/// only in punctuation (a line, then the next one quoting it back), which the
/// fuzzy test folds together and silently drops.
pub(crate) fn same_line(a: &str, b: &str) -> bool {
    let mut a_words = a.split_whitespace();
    let mut b_words = b.split_whitespace();
    loop {
        match (a_words.next(), b_words.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if eq_ignore_case(x, y) => continue,
            _ => return false,
        }
    }
}

/// Unicode-aware case-insensitive compare that allocates nothing — Polish
/// diacritics must fold correctly, so `eq_ignore_ascii_case` will not do.
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

pub(crate) fn is_prefix_extension(prev: &str, cur: &str, threshold: f64) -> bool {
    if prev.is_empty() || cur.is_empty() {
        return false;
    }
    let prev_len = prev.chars().count();
    let cur_len = cur.chars().count();
    if cur_len <= prev_len {
        return false;
    }
    let prev_chars: Vec<char> = prev.chars().collect();
    is_prefix_extension_chars(&prev_chars, &cur.chars().collect::<Vec<_>>(), threshold)
}

/// Same definition as [`is_prefix_extension`] but takes the prev slice whole
/// and a `cur_chars` slice whose length carries the "strictly longer" check.
/// The caller slices off the `prev_len` prefix from `cur` itself if it already
/// holds `cur` as chars, removing the per-compare `take(prev_len).collect()`
/// allocation the public version pays.
pub(crate) fn is_prefix_extension_chars(prev_chars: &[char], cur: &[char], threshold: f64) -> bool {
    if prev_chars.is_empty() || cur.is_empty() {
        return false;
    }
    if cur.len() <= prev_chars.len() {
        return false;
    }
    // Score only the `prev_chars`-long prefix of `cur` — matches the public
    // version's `cur.chars().take(prev_len)` semantics.
    gr_rapidfuzz::distance::indel_normalized_similarity(
        prev_chars,
        &cur[..prev_chars.len()],
        threshold,
    ) >= threshold
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similarity_gte_matches_open_form() {
        for (a, b, t) in [
            ("Hello world", "Hello world", 0.85),
            ("Hello world", "hello world", 0.85),
            ("Hello world", "Hello worlx", 0.85),
            ("abc", "xyz", 0.5),
            ("", "", 0.0),
            ("", "abc", 0.5),
            ("abc", "", 0.5),
        ] {
            let open = similarity(a, b) >= t;
            let cut = similarity_gte(a, b, t);
            assert_eq!(
                open, cut,
                "mismatch for ({:?}, {:?}, t={}): open={}, cut={}",
                a, b, t, open, cut
            );
        }
    }

    #[test]
    fn similarity_gte_empty_treats_identical_as_one() {
        assert!(similarity_gte("", "", 0.0));
        assert!(similarity_gte("", "x", 0.0));
        assert!(similarity_gte("", "", 1.0));
        assert!(!similarity_gte("", "x", 1.0));
    }

    #[test]
    fn same_line_folds_case_and_whitespace_but_not_punctuation() {
        assert!(same_line("Przymknij się, co?", "przymknij   SIĘ,  co?"));
        assert!(same_line("", ""));
        // 0.92 similar, but a different pack line — punctuation is significant.
        assert!(!same_line("Przymknij się, co?", "„Przymknij się, co?”."));
        assert!(!same_line("Tak.", "Tak"));
        assert!(!same_line("", "x"));
    }

    #[test]
    fn is_prefix_extension_strictly_longer() {
        assert!(!is_prefix_extension("Hello world", "Hello", 0.85));
        assert!(!is_prefix_extension("Hello world", "Hello world", 0.85));
        assert!(!is_prefix_extension("Hello world", "Hi world", 0.85));
    }

    #[test]
    fn is_prefix_extension_clean_growth() {
        assert!(is_prefix_extension("Hello", "Hello world", 0.85));
        assert!(is_prefix_extension("Witaj", "Witaj świecie", 0.85));
    }

    #[test]
    fn is_prefix_extension_noisy_growth_passes() {
        assert!(is_prefix_extension(
            "Hello world",
            "Hello worlx friend",
            0.85
        ));
    }

    #[test]
    fn is_prefix_extension_empty_inputs_false() {
        assert!(!is_prefix_extension("", "abc", 0.85));
        assert!(!is_prefix_extension("abc", "", 0.85));
        assert!(!is_prefix_extension("", "", 0.85));
    }

    #[test]
    fn is_prefix_extension_unrelated_longer_text_false() {
        assert!(!is_prefix_extension("Tak.", "Nie, dziękuję.", 0.85));
    }
}
