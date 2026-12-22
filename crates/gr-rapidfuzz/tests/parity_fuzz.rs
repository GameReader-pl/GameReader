//! Parity tests for the fuzz scorers — mirrors `modules/rapidfuzz-cpp/test/tests-fuzz.cpp`.

use gr_rapidfuzz::fuzz::{
    partial_ratio, partial_ratio_alignment, partial_token_ratio, partial_token_set_ratio,
    partial_token_sort_ratio, qratio, ratio, token_ratio, token_set_ratio, token_sort_ratio,
    wratio, CachedPartialRatio, CachedPartialTokenRatio, CachedPartialTokenSetRatio,
    CachedPartialTokenSortRatio, CachedQRatio, CachedTokenRatio, CachedTokenSetRatio,
    CachedTokenSortRatio, CachedWRatio,
};

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

#[test]
fn ratio_basic() {
    // C++ reference: ratio("test", "test") == 100.0.
    assert!((ratio(&chars("test"), &chars("test")) - 100.0).abs() < 1e-9);
    // Empty vs empty → 100.
    assert!((ratio(&chars(""), &chars("")) - 100.0).abs() < 1e-9);
    // Empty vs non-empty → 0.
    assert_eq!(ratio(&chars(""), &chars("abc")), 0.0);
}

#[test]
fn partial_ratio_basic() {
    // Same strings → 100.
    assert!((partial_ratio(&chars("test"), &chars("test")) - 100.0).abs() < 1e-9);
    // partial_ratio finds the best window.
    let s = partial_ratio(&chars("aaaaab"), &chars("aaaabbbbbaaaab"));
    assert!(s >= 90.0, "partial_ratio = {}", s);
}

#[test]
fn cached_alignment_matches_the_uncached_call() {
    // `CachedPartialRatio::alignment` only hoists the preprocessing of `s1`
    // out of the loop; the answer must be identical.
    let cases = [
        ("aaaaab", "aaaabbbbbaaaab"),
        ("test", "a test string"),
        ("nothing alike", "completely different text here"),
        ("edge", "edge"),
        ("longer needle than hay", "short"),
    ];
    for (needle, hay) in cases {
        let (n, h) = (chars(needle), chars(hay));
        for cutoff in [0.0, 50.0, 85.0] {
            let direct = partial_ratio_alignment(&n, &h, cutoff);
            let cached = CachedPartialRatio::new(&n).alignment(&h, cutoff);
            assert!(
                (direct.score - cached.score).abs() < 1e-9,
                "{needle:?} in {hay:?} @ {cutoff}: {} vs {}",
                direct.score,
                cached.score
            );
        }
    }
}

#[test]
fn containment_finds_whole_needle_windows_only() {
    let hay = chars("prefix the whole needle suffix");
    let needle = chars("the whole needle");
    let hit = CachedPartialRatio::new(&needle)
        .containment(&hay, 85.0)
        .expect("contained");
    assert!((hit.score - 100.0).abs() < 1e-9);
    assert_eq!(&hay[hit.dest_start..hit.dest_end], &needle[..]);

    // A needle that only *overlaps* an end of the haystack is not contained
    // in it, even though `partial_ratio` scores that overlap highly.
    let hay = chars("needle");
    let needle = chars("a longer needle");
    assert!(partial_ratio(&needle, &hay) > 50.0);
    assert!(CachedPartialRatio::new(&needle)
        .containment(&hay, 85.0)
        .is_none());
}

#[test]
fn may_contain_never_rejects_a_window_that_would_score() {
    // The prefilter is an upper bound: whenever the full search finds a
    // qualifying window, the cheap test must have let it through.
    let hay: Vec<char> = chars("Sporo rzeczy może ci się wydać dziwnych, ale wszystkie są istotne");
    let needles = [
        "ale wszystkie są istotne",
        "ale wszystkle sa istotne",
        "moze ci sie wydac dziwnych",
        "zupełnie inny tekst bez związku",
        "wszystkie",
    ];
    for needle in needles {
        let n = chars(needle);
        let scorer = CachedPartialRatio::new(&n);
        let full = if n.len() <= hay.len() {
            partial_ratio_alignment(&n, &hay, 85.0).score
        } else {
            0.0
        };
        if full >= 85.0 {
            assert!(
                scorer.may_contain(&hay, 85.0),
                "prefilter wrongly rejected {needle:?} (score {full})"
            );
        }
    }
}

#[test]
fn token_sort_ratio_basic() {
    // Sorted same words → 100.
    assert!(
        (token_sort_ratio::<char>("fuzzy wuzzy was a bear", "wuzzy fuzzy was a bear") - 100.0)
            .abs()
            < 1e-9
    );
}

#[test]
fn token_set_ratio_basic() {
    // All words common → 100.
    assert!((token_set_ratio("fuzzy wuzzy bear", "fuzzy wuzzy bear") - 100.0).abs() < 1e-9);
    // One side is a subset of the other → 100.
    assert!((token_set_ratio("fuzzy bear", "fuzzy bear panda") - 100.0).abs() < 1e-9);
}

#[test]
fn partial_token_ratio_basic() {
    // Some token overlap → 100 via the short-circuit.
    assert!((partial_token_ratio("fuzzy wuzzy bear", "bear is fuzzy") - 100.0).abs() < 1e-9);
}

#[test]
fn wratio_basic() {
    // Same strings → 100.
    assert!((wratio("test", "test") - 100.0).abs() < 1e-9);
    // testWRatioPartialMatch: a partial match is scaled by 0.9.
    let s1 = "new york mets";
    let s3 = "the wonderful new york mets";
    assert!(
        (wratio(s1, s3) - 90.0).abs() < 0.0001,
        "wratio = {}",
        wratio(s1, s3)
    );
    // testWRatioMisorderedMatch: misordered full match scaled by 0.95.
    let s4 = "new york mets vs atlanta braves";
    let s5 = "atlanta braves vs new york mets";
    assert!(
        (wratio(s4, s5) - 95.0).abs() < 0.0001,
        "wratio = {}",
        wratio(s4, s5)
    );
}

#[test]
fn qratio_basic() {
    assert!((qratio(&chars("test"), &chars("test")) - 100.0).abs() < 1e-9);
    // Empty input → 0 (FuzzyWuzzy convention).
    assert_eq!(qratio(&chars(""), &chars("abc")), 0.0);
}

/// Sentence pairs chosen to exercise the branches the token-based scorers
/// each carry: both empty, one empty, identical tokens, disjoint tokens, a
/// strict subset/superset relationship, partial overlap with a remainder on
/// both sides, duplicate tokens (the `dedupe()` path), and a single shared
/// token buried among otherwise-disjoint ones (the `partial_token_*`
/// short-circuit vs. its fallthrough).
const TOKEN_PAIRS: &[(&str, &str)] = &[
    ("", ""),
    ("", "fuzzy wuzzy"),
    ("fuzzy wuzzy", ""),
    ("fuzzy wuzzy bear", "fuzzy wuzzy bear"),
    ("completely different", "nothing alike here"),
    ("fuzzy bear", "fuzzy bear panda extra"),
    ("fuzzy bear panda extra", "fuzzy bear"),
    ("fuzzy wuzzy was a bear", "wuzzy fuzzy was a bear"),
    ("the quick brown fox", "a slow red fox jumped"),
    ("aa bb aa cc bb", "cc aa bb"),
    ("shared unrelatedword", "totally different shared"),
    ("New York Mets", "Atlanta Braves"),
];

#[test]
fn token_sort_ratio_cached_matches_free_function_across_pairs() {
    for &(s1, s2) in TOKEN_PAIRS {
        let expected = token_sort_ratio::<char>(s1, s2);
        assert!(
            (0.0..=100.0).contains(&expected),
            "{s1:?} vs {s2:?} out of range"
        );
        let cached = CachedTokenSortRatio::new(s1);
        let got = cached.similarity(s2);
        assert!(
            (got - expected).abs() < 1e-9,
            "{s1:?} vs {s2:?}: {got} != {expected}"
        );

        let expected_partial = partial_token_sort_ratio(s1, s2);
        assert!((0.0..=100.0).contains(&expected_partial));
        let cached_partial = CachedPartialTokenSortRatio::new(s1);
        let got_partial = cached_partial.similarity(s2);
        assert!(
            (got_partial - expected_partial).abs() < 1e-9,
            "{s1:?} vs {s2:?} (partial): {got_partial} != {expected_partial}"
        );
    }
}

#[test]
fn token_set_ratio_cached_matches_free_function_across_pairs() {
    for &(s1, s2) in TOKEN_PAIRS {
        let expected = token_set_ratio(s1, s2);
        assert!((0.0..=100.0).contains(&expected));
        let cached = CachedTokenSetRatio::new(s1);
        let got = cached.similarity(s2);
        assert!(
            (got - expected).abs() < 1e-9,
            "{s1:?} vs {s2:?}: {got} != {expected}"
        );

        let expected_partial = partial_token_set_ratio(s1, s2);
        assert!((0.0..=100.0).contains(&expected_partial));
        let cached_partial = CachedPartialTokenSetRatio::new(s1);
        let got_partial = cached_partial.similarity(s2);
        assert!(
            (got_partial - expected_partial).abs() < 1e-9,
            "{s1:?} vs {s2:?} (partial): {got_partial} != {expected_partial}"
        );
    }
}

#[test]
fn token_ratio_cached_matches_free_function_across_pairs() {
    for &(s1, s2) in TOKEN_PAIRS {
        let expected = token_ratio(s1, s2);
        assert!((0.0..=100.0).contains(&expected));
        let cached = CachedTokenRatio::new(s1);
        let got = cached.similarity(s2);
        assert!(
            (got - expected).abs() < 1e-9,
            "{s1:?} vs {s2:?}: {got} != {expected}"
        );

        let expected_partial = partial_token_ratio(s1, s2);
        assert!((0.0..=100.0).contains(&expected_partial));
        let cached_partial = CachedPartialTokenRatio::new(s1);
        let got_partial = cached_partial.similarity(s2);
        assert!(
            (got_partial - expected_partial).abs() < 1e-9,
            "{s1:?} vs {s2:?} (partial): {got_partial} != {expected_partial}"
        );
    }
}

#[test]
fn token_ratio_beats_plain_ratio_when_token_order_differs() {
    // "fuzzy wuzzy was a bear" vs "wuzzy fuzzy was a bear": identical
    // multiset of tokens, different order. Plain `ratio` sees this as a
    // handful of character-level edits; `token_ratio`'s sorted-token
    // comparison must recognize it as a perfect match, and therefore score
    // at least as high (it takes the max of several alignments).
    let s1 = "fuzzy wuzzy was a bear";
    let s2 = "wuzzy fuzzy was a bear";
    let plain = ratio(
        &s1.chars().collect::<Vec<_>>(),
        &s2.chars().collect::<Vec<_>>(),
    );
    let sorted = token_ratio(s1, s2);
    assert!((sorted - 100.0).abs() < 1e-9);
    assert!(sorted >= plain);
}

#[test]
fn qratio_and_cached_qratio_agree_for_char_and_u8() {
    let cases: &[(&str, &str)] = &[
        ("", ""),
        ("", "abc"),
        ("test", "test"),
        ("kitten", "sitting"),
    ];
    for &(s1, s2) in cases {
        let c1 = chars(s1);
        let c2 = chars(s2);
        let expected = qratio(&c1, &c2);
        let cached = CachedQRatio::new(&c1);
        assert!(
            (cached.similarity(&c2) - expected).abs() < 1e-9,
            "{s1:?} vs {s2:?} (char)"
        );

        let b1: Vec<u8> = s1.bytes().collect();
        let b2: Vec<u8> = s2.bytes().collect();
        let expected_u8 = qratio(&b1, &b2);
        let cached_u8 = CachedQRatio::new(&b1);
        assert!(
            (cached_u8.similarity(&b2) - expected_u8).abs() < 1e-9,
            "{s1:?} vs {s2:?} (u8)"
        );
        assert!(
            (expected - expected_u8).abs() < 1e-9,
            "char/u8 qratio must agree for ASCII"
        );
    }
}

#[test]
fn wratio_cached_matches_free_function_and_exercises_every_length_ratio_branch() {
    let cases: &[(&str, &str)] = &[
        // len_ratio < 1.5 (comparable lengths).
        ("new york mets", "the wonderful new york mets"),
        ("test", "test"),
        // 1.5 <= len_ratio <= 8.0 (partial_scale = 0.9).
        ("mets", "new york mets are great this season"),
        // len_ratio > 8.0 (partial_scale = 0.6).
        (
            "a",
            "a very much longer string than the needle by far indeed",
        ),
        ("", "nonempty"),
        ("nonempty", ""),
    ];
    for &(s1, s2) in cases {
        let expected = wratio(s1, s2);
        assert!(
            (0.0..=100.0).contains(&expected),
            "{s1:?} vs {s2:?} out of range: {expected}"
        );
        let cached = CachedWRatio::new(s1);
        let got = cached.similarity(s2);
        assert!(
            (got - expected).abs() < 1e-9,
            "{s1:?} vs {s2:?}: {got} != {expected}"
        );
    }
}
