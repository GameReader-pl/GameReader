//! Direct unit tests for the internal-only helpers in `details::*` that have
//! no C++ oracle equivalent to diff against (per `AGENTS.md`'s fallback
//! rule): `GrowingHashmap` / `HybridGrowingHashmap`, the generic
//! `DistanceMetric` / `SimilarityMetric` trait machinery in
//! `details::metrics` (currently unused by any concrete algorithm in this
//! crate — nothing implements those traits — so this is the only way to
//! exercise it), `BitMatrix` / `BitMatrixView` / `ShiftedBitMatrix`, `CharSet`,
//! and the small `details::mod` predicates/slicers. Each test asserts a
//! hand-derived expected value for a hand-picked input, per the stated
//! fallback methodology.
//!
//! `postfix` (mirrors `prefix`, which the C++ tests do cover) is included
//! here too since there is no dedicated upstream `tests-Postfix.cpp` to pull
//! fixtures from.

use gr_rapidfuzz::details::metrics::{
    distance_from_similarity, normalized_distance, normalized_distance_similarity,
    normalized_similarity, normalized_similarity_similarity, BitMatrix, BitMatrixView,
    DistanceMetric, ShiftedBitMatrix, SimilarityMetric,
};
use gr_rapidfuzz::details::{
    abs_diff_detail, is_space_byte, is_space_char, remove_common_affix, remove_common_prefix,
    remove_common_suffix, skip_prefix, skip_suffix, CharSet, GrowingHashmap, HybridGrowingHashmap,
};
use gr_rapidfuzz::distance::{
    postfix_distance, postfix_normalized_similarity, postfix_similarity, CachedPostfix,
};

// ---------------------------------------------------------------------
// GrowingHashmap / HybridGrowingHashmap.
// ---------------------------------------------------------------------

#[test]
fn growing_hashmap_starts_empty_and_allocates_on_first_write() {
    let map: GrowingHashmap<char, usize> = GrowingHashmap::new();
    assert!(map.is_empty());
    assert_eq!(map.size(), 0);
    // `capacity()` is `mask + 1`; before the backing `Vec` is allocated
    // `mask == 0`, so this is `1`, not `0` — a fresh map reports capacity
    // for the allocation it would perform on first write, not "no room".
    assert_eq!(map.capacity(), 1);
    assert_eq!(map.get('a'), None);
}

#[test]
fn growing_hashmap_get_mut_inserts_default_then_updates() {
    let mut map: GrowingHashmap<char, usize> = GrowingHashmap::new();
    assert_eq!(*map.get_mut('a'), 0); // Default::default()
    *map.get_mut('a') = 5;
    assert_eq!(map.get('a'), Some(5));
    assert_eq!(map.size(), 1);
    assert!(map.capacity() >= 1);

    // Re-fetching the same key must not create a second entry.
    *map.get_mut('a') += 1;
    assert_eq!(map.get('a'), Some(6));
    assert_eq!(map.size(), 1);
}

#[test]
fn growing_hashmap_grows_past_initial_capacity_without_losing_entries() {
    let mut map: GrowingHashmap<u32, u32> = GrowingHashmap::new();
    // Insert enough distinct keys to force at least one internal `grow()`
    // (the initial table is 8 slots, resized at 2/3 full).
    for k in 0..200u32 {
        *map.get_mut(k) = k * 10;
    }
    assert_eq!(map.size(), 200);
    assert!(map.capacity() >= 200);
    for k in 0..200u32 {
        assert_eq!(map.get(k), Some(k * 10), "lost key {k} across grow()");
    }
    assert_eq!(map.get(9999), None);
}

#[test]
fn growing_hashmap_default_matches_new() {
    let map: GrowingHashmap<char, usize> = Default::default();
    assert!(map.is_empty());
}

#[test]
fn hybrid_growing_hashmap_ascii_fast_path_and_map_fallback() {
    let mut map: HybridGrowingHashmap<char, usize> = HybridGrowingHashmap::new();
    // ASCII goes through the fixed [Option<V>; 256] fast path.
    *map.get_mut('a') = 1;
    assert_eq!(map.get_ascii(b'a'), Some(1));
    assert_eq!(map.get('a'), Some(1));

    // Non-ASCII (> 0xFF) falls through to the inner `GrowingHashmap`.
    *map.get_mut('中') = 42;
    assert_eq!(map.get('中'), Some(42));
    assert_eq!(map.get_ascii(b'a'), Some(1), "ascii fast path unaffected");

    // Untouched keys are absent from both paths.
    assert_eq!(map.get('z'), None);
    assert_eq!(map.get('文'), None);

    let default_map: HybridGrowingHashmap<char, usize> = HybridGrowingHashmap::default();
    assert_eq!(default_map.get('a'), None);
}

// ---------------------------------------------------------------------
// `details::metrics` generic trait machinery — unused by any concrete
// algorithm in this crate (nothing implements `DistanceMetric` /
// `SimilarityMetric`), so exercised here directly by wrapping two already-
// verified free functions (`levenshtein_distance`, `lcs_seq_similarity`).
// ---------------------------------------------------------------------

struct LevenshteinMetric;

impl DistanceMetric for LevenshteinMetric {
    type Input = char;
    fn maximum(s1: &[char], s2: &[char]) -> usize {
        s1.len().max(s2.len())
    }
    fn distance(s1: &[char], s2: &[char], score_cutoff: usize) -> usize {
        gr_rapidfuzz::distance::levenshtein_distance(
            s1,
            s2,
            gr_rapidfuzz::common::LevenshteinWeightTable::default(),
            score_cutoff,
        )
    }
}

struct LcsSeqMetric;

impl SimilarityMetric for LcsSeqMetric {
    type Input = char;
    fn maximum(s1: &[char], s2: &[char]) -> usize {
        s1.len().max(s2.len())
    }
    fn similarity(s1: &[char], s2: &[char], score_cutoff: usize) -> usize {
        gr_rapidfuzz::distance::lcs_seq_similarity(s1, s2, score_cutoff)
    }
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

#[test]
fn normalized_distance_generic_matches_hand_computed_levenshtein_ratio() {
    let s1 = chars("kitten");
    let s2 = chars("sitting");
    // levenshtein_distance("kitten","sitting") == 3, maximum == 7.
    let got = normalized_distance::<LevenshteinMetric>(&s1, &s2, 1.0);
    assert!((got - 3.0 / 7.0).abs() < 1e-9);

    // A cutoff tighter than the true ratio must saturate to 1.0.
    let got_cut = normalized_distance::<LevenshteinMetric>(&s1, &s2, 0.1);
    assert_eq!(got_cut, 1.0);

    // Identical strings normalize to 0 distance regardless of cutoff.
    let got_zero = normalized_distance::<LevenshteinMetric>(&s1, &s1, 0.5);
    assert_eq!(got_zero, 0.0);
}

#[test]
fn normalized_similarity_generic_is_one_minus_normalized_distance() {
    let s1 = chars("kitten");
    let s2 = chars("sitting");
    let got = normalized_similarity::<LevenshteinMetric>(&s1, &s2, 0.0);
    assert!((got - (1.0 - 3.0 / 7.0)).abs() < 1e-9);

    // A similarity cutoff above the true value must floor to 0.0.
    let got_cut = normalized_similarity::<LevenshteinMetric>(&s1, &s2, 0.99);
    assert_eq!(got_cut, 0.0);
}

#[test]
fn distance_from_similarity_generic_inverts_a_similarity_metric() {
    let s1 = chars("aaaa");
    let s2 = chars("aaaa");
    // lcs_seq_similarity(aaaa,aaaa,0) == 4 == maximum, so the derived
    // "distance" must be 0.
    let got = distance_from_similarity::<LcsSeqMetric>(&s1, &s2, usize::MAX);
    assert_eq!(got, 0);

    let s3 = chars("aabb");
    let s4 = chars("bbaa");
    // LCS("aabb","bbaa") == 2 ("aa" or "bb"), maximum == 4, so the derived
    // distance is 4 - 2 == 2.
    let got2 = distance_from_similarity::<LcsSeqMetric>(&s3, &s4, usize::MAX);
    assert_eq!(got2, 2);
}

#[test]
fn normalized_similarity_similarity_and_normalized_distance_similarity_agree() {
    let s1 = chars("aabb");
    let s2 = chars("bbaa");
    let sim = normalized_similarity_similarity::<LcsSeqMetric>(&s1, &s2, 0.0);
    let dist = normalized_distance_similarity::<LcsSeqMetric>(&s1, &s2, 1.0);
    assert!((sim - (1.0 - dist)).abs() < 1e-9, "sim={sim} dist={dist}");
    assert!((dist - 0.5).abs() < 1e-9, "expected 2/4 == 0.5, got {dist}");
}

// ---------------------------------------------------------------------
// `BitMatrix` / `BitMatrixView` / `ShiftedBitMatrix` — pure data structures
// with no upstream oracle; direct construction + accessor checks.
// ---------------------------------------------------------------------

#[test]
fn bit_matrix_rows_and_mutation_are_independent() {
    let mut m: BitMatrix<u64> = BitMatrix::new(3, 2, 0);
    assert_eq!(m.rows(), 3);
    assert_eq!(m.cols(), 2);
    assert_eq!(m.row(0), &[0, 0]);

    m.row_mut(1)[0] = 7;
    m.row_mut(1)[1] = 9;
    assert_eq!(m.row(1), &[7, 9]);
    assert_eq!(m.row(0), &[0, 0], "row 0 must be untouched");
    assert_eq!(m.row(2), &[0, 0], "row 2 must be untouched");
}

#[test]
fn bit_matrix_view_reads_a_flat_slice() {
    let data = [10u64, 20, 30, 40];
    let view = BitMatrixView::new(&data, 2);
    assert_eq!(*view.get(0), 10);
    assert_eq!(*view.get(3), 40);
}

#[test]
fn shifted_bit_matrix_test_bit_respects_row_offset() {
    let mut m: ShiftedBitMatrix<u64> = ShiftedBitMatrix::new(2, 1, 0);
    // Row 0: no offset, bit 3 set directly.
    m.row_mut(0)[0] = 1u64 << 3;
    assert!(m.test_bit(0, 3, false));
    assert!(!m.test_bit(0, 4, false));

    // Row 1: offset of +2 means logical column `c` reads physical bit
    // `c - 2`; a column below the offset returns the default.
    m.set_offset(1, 2);
    m.row_mut(1)[0] = 1u64 << 1; // physical bit 1 == logical column 3
    assert!(m.test_bit(1, 3, false));
    assert!(!m.test_bit(1, 4, true), "unset bit must ignore the default");
    assert!(
        m.test_bit(1, 1, true),
        "below offset must return the default"
    );
    assert!(!m.test_bit(1, 1, false), "below offset with default=false");
}

// ---------------------------------------------------------------------
// `CharSet<CharT>` — `u8` fast path vs. wide (`char`) `BTreeSet` fallback.
// ---------------------------------------------------------------------

#[test]
fn char_set_u8_backing_is_a_fixed_256_table() {
    let mut set: CharSet<u8> = CharSet::new();
    assert!(!set.find(b'a'));
    set.insert(b'a');
    set.insert(b'z');
    assert!(set.find(b'a'));
    assert!(set.find(b'z'));
    assert!(!set.find(b'b'));
    // Re-inserting is a no-op, not an error.
    set.insert(b'a');
    assert!(set.find(b'a'));
}

#[test]
fn char_set_wide_backing_uses_btreeset_fallback() {
    let mut set: CharSet<char> = CharSet::new();
    assert!(!set.find('中'));
    set.insert('中');
    set.insert('a'); // still stored in the BTreeSet, since CharT == char
    assert!(set.find('中'));
    assert!(set.find('a'));
    assert!(!set.find('文'));

    // `find` is generic over the probe type via `ToKey` — probing with `u8`
    // for an ASCII member stored in a wide `CharSet<char>` must still hit.
    assert!(set.find(b'a'));
    assert!(!set.find(b'b'));
}

#[test]
fn char_set_default_is_empty() {
    let set: CharSet<char> = CharSet::default();
    assert!(!set.find('a'));
    let set_u8: CharSet<u8> = CharSet::default();
    assert!(!set_u8.find(b'a'));
}

// ---------------------------------------------------------------------
// `details::mod` predicates / slicers.
// ---------------------------------------------------------------------

#[test]
fn is_space_predicates_match_the_documented_dispatch_tables() {
    for &b in &[0x09u8, 0x0A, 0x0B, 0x0C, 0x0D, 0x1C, 0x1D, 0x1E, 0x1F, 0x20] {
        assert!(is_space_byte(b), "{b:#x} should be a byte space");
    }
    for b in 0u8..=255 {
        if !matches!(
            b,
            0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x1C | 0x1D | 0x1E | 0x1F | 0x20
        ) {
            assert!(!is_space_byte(b), "{b:#x} should not be a byte space");
        }
    }

    // char variant additionally covers NBSP, U+0085, and general Unicode
    // space separators, which the byte variant cannot represent.
    assert!(is_space_char(' '));
    assert!(is_space_char('\u{00A0}')); // NBSP
    assert!(is_space_char('\u{2003}')); // EM SPACE
    assert!(is_space_char('\u{3000}')); // IDEOGRAPHIC SPACE
    assert!(!is_space_char('a'));
    assert!(!is_space_char('中'));
}

#[test]
fn abs_diff_detail_is_symmetric() {
    assert_eq!(abs_diff_detail(5, 3), 2);
    assert_eq!(abs_diff_detail(3, 5), 2);
    assert_eq!(abs_diff_detail(4, 4), 0);
    assert_eq!(abs_diff_detail(0, 0), 0);
}

#[test]
fn skip_prefix_and_suffix_clip_at_the_slice_bounds() {
    let data = [1, 2, 3, 4, 5];
    assert_eq!(skip_prefix(&data, 2), &[3, 4, 5]);
    assert_eq!(skip_prefix(&data, 0), &data[..]);
    assert_eq!(skip_prefix(&data, 100), &[] as &[i32]);

    assert_eq!(skip_suffix(&data, 2), &[1, 2, 3]);
    assert_eq!(skip_suffix(&data, 0), &data[..]);
    assert_eq!(skip_suffix(&data, 100), &[] as &[i32]);
}

// ---------------------------------------------------------------------
// `remove_common_prefix` / `remove_common_suffix` / `remove_common_affix`
// (used throughout the crate, but not otherwise exercised on their own
// return values / in-place slice mutation across edge cases).
// ---------------------------------------------------------------------

#[test]
fn remove_common_affix_trims_both_ends_and_reports_counts() {
    let a: Vec<char> = "prefixMIDDLEsuffix".chars().collect();
    let b: Vec<char> = "prefixOTHERsuffix".chars().collect();
    let mut sa = a.as_slice();
    let mut sb = b.as_slice();
    let (prefix, suffix) = remove_common_affix(&mut sa, &mut sb);
    assert_eq!(prefix, "prefix".len());
    assert_eq!(suffix, "suffix".len());
    assert_eq!(sa.iter().collect::<String>(), "MIDDLE");
    assert_eq!(sb.iter().collect::<String>(), "OTHER");
}

#[test]
fn remove_common_prefix_and_suffix_stop_at_full_overlap() {
    let a: Vec<char> = "aa".chars().collect();
    let b: Vec<char> = "aa".chars().collect();
    let mut sa = a.as_slice();
    let mut sb = b.as_slice();
    let prefix = remove_common_prefix(&mut sa, &mut sb);
    assert_eq!(prefix, 2);
    assert!(sa.is_empty() && sb.is_empty());

    let mut sa2 = a.as_slice();
    let mut sb2 = b.as_slice();
    let suffix = remove_common_suffix(&mut sa2, &mut sb2);
    assert_eq!(suffix, 2);
    assert!(sa2.is_empty() && sb2.is_empty());
}

#[test]
fn remove_common_prefix_empty_inputs_are_a_no_op() {
    let a: Vec<char> = Vec::new();
    let b: Vec<char> = "abc".chars().collect();
    let mut sa = a.as_slice();
    let mut sb = b.as_slice();
    assert_eq!(remove_common_prefix(&mut sa, &mut sb), 0);
    assert_eq!(sb.len(), 3);
}

// ---------------------------------------------------------------------
// `Postfix` — mirrors `Prefix`, which the parity tests already cover;
// there is no dedicated upstream `tests-Postfix.cpp` fixture file, so these
// are hand-derived expected values (the fallback the AGENTS.md methodology
// calls for when no oracle exists).
// ---------------------------------------------------------------------

#[test]
fn postfix_distance_counts_trailing_matches() {
    assert_eq!(postfix_distance(&chars(""), &chars(""), usize::MAX), 0);
    assert_eq!(
        postfix_distance(&chars("worldhello"), &chars("xhello"), usize::MAX),
        "hello".len()
    );
    assert_eq!(
        postfix_distance(&chars("foo"), &chars("bar"), usize::MAX),
        0
    );
    // Cutoff sentinel: the true suffix (5) exceeds cutoff 2.
    assert_eq!(
        postfix_distance(&chars("worldhello"), &chars("xhello"), 2),
        3
    );
}

#[test]
fn postfix_similarity_and_normalized_similarity_match_prefix_shape() {
    let s1 = chars("worldhello");
    let s2 = chars("xhello");
    let sim = postfix_similarity(&s1, &s2, 0);
    // `postfix_similarity`'s own `maximum` is max(len1, len2) = 10 (mirrors
    // `prefix_similarity`); with a cutoff of 0 the whole suffix match (5)
    // is reported as-is: sim = 10 - 5 = 5.
    assert_eq!(sim, 5);

    // The *normalized* variant divides by min(len1, len2) = 6 instead
    // (also mirroring `prefix_normalized_similarity`), giving 5/6.
    let norm = postfix_normalized_similarity(&s1, &s2, 0.0);
    assert!((norm - (5.0 / 6.0)).abs() < 1e-9);

    // A cutoff tight enough that the reported similarity must drop to 0.
    assert_eq!(postfix_similarity(&s1, &s2, 8), 0);

    // Empty vs empty normalizes to 1.0 (the "both empty" special case).
    assert_eq!(
        postfix_normalized_similarity(&chars(""), &chars(""), 0.0),
        1.0
    );
    // Empty vs non-empty normalizes to 0.0.
    assert_eq!(
        postfix_normalized_similarity(&chars(""), &chars("abc"), 0.0),
        0.0
    );
}

#[test]
fn cached_postfix_matches_the_free_functions() {
    let s1 = chars("worldhello");
    let s2 = chars("xhello");
    let cached = CachedPostfix::new(&s1);
    assert_eq!(
        cached.distance(&s2, usize::MAX),
        postfix_distance(&s1, &s2, usize::MAX)
    );
    assert_eq!(cached.similarity(&s2, 0), postfix_similarity(&s1, &s2, 0));
    assert!(
        (cached.normalized_similarity(&s2, 0.0) - postfix_normalized_similarity(&s1, &s2, 0.0))
            .abs()
            < 1e-9
    );
}
