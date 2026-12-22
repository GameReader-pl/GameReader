//! Naive-reference fuzz tests — each reference function here is a direct,
//! unoptimized translation of the corresponding vendored
//! `modules/rapidfuzz-cpp/rapidfuzz_reference/*.hpp` file (a plain DP matrix
//! for the edit-distance metrics, a plain windowed scan for Jaro). Diffing
//! the crate's bit-parallel / cached implementations against these across
//! many length classes (short mbleven-style, the 64-char PMV/word boundary,
//! multi-word block sizes up to 512+ chars) and alphabets (narrow ASCII,
//! wide ASCII, and non-Latin1 Unicode that forces the `BitvectorHashmap` /
//! `CharSet` wide-char fallbacks) is the same cross-check methodology
//! upstream `rapidfuzz-cpp` itself uses to validate the optimized paths
//! against `rapidfuzz_reference` (see `AGENTS.md`).
//!
//! Everything here uses a small deterministic PRNG (no external dependency)
//! so failures reproduce exactly from the seed printed in the assertion
//! message.

use std::collections::HashMap;

use gr_rapidfuzz::common::LevenshteinWeightTable;
use gr_rapidfuzz::distance::{
    damerau_levenshtein_distance, hamming_distance, hamming_normalized_distance,
    hamming_normalized_similarity, hamming_similarity, indel_distance, jaro_similarity,
    jaro_winkler_similarity, levenshtein_distance, osa_distance, osa_normalized_similarity,
    CachedDamerauLevenshtein, CachedHamming, CachedJaro, CachedJaroWinkler, CachedLevenshtein,
    CachedOSA,
};
use gr_rapidfuzz::fuzz::{ratio, CachedRatio};

// ---------------------------------------------------------------------
// Deterministic PRNG (xorshift64*) + string generators.
// ---------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn string(&mut self, len: usize, alphabet: &[char]) -> Vec<char> {
        (0..len)
            .map(|_| alphabet[self.next_usize(alphabet.len())])
            .collect()
    }
}

const NARROW: &[char] = &['a', 'b', 'c'];
const WIDE_UNICODE: &[char] = &[
    'a', 'b', 'c', 'd', 'ą', 'ć', 'ę', 'ł', 'ń', 'ó', 'ś', 'ź', 'ż', 'я', 'ф', 'ю', '中', '文',
];

const LENGTHS: &[usize] = &[
    0, 1, 2, 3, 5, 8, 13, 21, 34, 55, 63, 64, 65, 66, 100, 130, 200, 260,
];

// ---------------------------------------------------------------------
// Reference implementations (ports of rapidfuzz_reference/*.hpp).
// ---------------------------------------------------------------------

fn ref_levenshtein(s1: &[char], s2: &[char], w: (usize, usize, usize)) -> usize {
    let (ins, del, rep) = w;
    let (len1, len2) = (s1.len(), s2.len());
    let mut m = vec![vec![0usize; len2 + 1]; len1 + 1];
    for (i, row) in m.iter_mut().enumerate() {
        row[0] = i * del;
    }
    for (j, cell) in m[0].iter_mut().enumerate() {
        *cell = j * ins;
    }
    for i in 0..len1 {
        for j in 0..len2 {
            let cost = if s1[i] == s2[j] { 0 } else { rep };
            m[i + 1][j + 1] = (m[i][j + 1] + del)
                .min(m[i + 1][j] + ins)
                .min(m[i][j] + cost);
        }
    }
    m[len1][len2]
}

/// `pad = true` Hamming: mismatches over the shared prefix, plus the tail of
/// whichever side is longer (each tail char counts as a mismatch).
fn ref_hamming_padded(s1: &[char], s2: &[char]) -> usize {
    let min_len = s1.len().min(s2.len());
    let mismatches = (0..min_len).filter(|&i| s1[i] != s2[i]).count();
    mismatches + s1.len().max(s2.len()) - min_len
}

/// True (unrestricted) Damerau-Levenshtein via the Lowrance-Wagner / DPR
/// matrix — direct port of `rapidfuzz_reference::damerau_levenshtein_matrix`.
fn ref_damerau_levenshtein(s1: &[char], s2: &[char]) -> usize {
    let (len1, len2) = (s1.len(), s2.len());
    let infinite = len1 + len2;
    let mut da: HashMap<char, usize> = HashMap::new();
    let mut m = vec![vec![0usize; len2 + 2]; len1 + 2];
    m[0][0] = infinite;
    for i in 0..=len1 {
        m[i + 1][0] = infinite;
        m[i + 1][1] = i;
    }
    for j in 0..=len2 {
        m[0][j + 1] = infinite;
        m[1][j + 1] = j;
    }
    for pos1 in 0..len1 {
        let mut db = 0usize;
        for pos2 in 0..len2 {
            let i1 = *da.get(&s2[pos2]).unwrap_or(&0);
            let j1 = db;
            let mut cost = 1usize;
            if s1[pos1] == s2[pos2] {
                cost = 0;
                db = pos2 + 1;
            }
            let a = m[pos1 + 1][pos2 + 1] + cost;
            let b = m[pos1 + 2][pos2 + 1] + 1;
            let c = m[pos1 + 1][pos2 + 2] + 1;
            let d = m[i1][j1] + (pos1 - i1) + 1 + (pos2 - j1);
            m[pos1 + 2][pos2 + 2] = a.min(b).min(c).min(d);
        }
        da.insert(s1[pos1], pos1 + 1);
    }
    m[len1 + 1][len2 + 1]
}

/// Optimal String Alignment — single *adjacent* transposition only. Direct
/// port of `rapidfuzz_reference::osa_matrix`.
fn ref_osa(s1: &[char], s2: &[char]) -> usize {
    let (len1, len2) = (s1.len(), s2.len());
    let mut m = vec![vec![0usize; len2 + 1]; len1 + 1];
    for (i, row) in m.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in m[0].iter_mut().enumerate() {
        *cell = j;
    }
    for pos1 in 0..len1 {
        for pos2 in 0..len2 {
            let cost = if s1[pos1] == s2[pos2] { 0 } else { 1 };
            let mut v = (m[pos1][pos2 + 1] + 1)
                .min(m[pos1 + 1][pos2] + 1)
                .min(m[pos1][pos2] + cost);
            if pos1 > 0 && pos2 > 0 && s1[pos1] == s2[pos2 - 1] && s1[pos1 - 1] == s2[pos2] {
                v = v.min(m[pos1 - 1][pos2 - 1] + cost);
            }
            m[pos1 + 1][pos2 + 1] = v;
        }
    }
    m[len1][len2]
}

/// Direct port of `rapidfuzz_reference::jaro_similarity` (the plain O(n *
/// bound) windowed scan, no bit-parallelism).
fn ref_jaro_similarity(s1: &[char], s2: &[char]) -> f64 {
    let (p_len, t_len) = (s1.len(), s2.len());
    if p_len == 0 || t_len == 0 {
        return if p_len == 0 && t_len == 0 { 1.0 } else { 0.0 };
    }
    let mut p_flag = vec![false; p_len];
    let mut t_flag = vec![false; t_len];
    let bound = {
        let b = p_len.max(t_len) / 2;
        if b > 0 {
            b - 1
        } else {
            0
        }
    };
    let mut common = 0usize;
    for i in 0..t_len {
        let lowlim = i.saturating_sub(bound);
        let hilim = (i + bound).min(p_len - 1);
        for j in lowlim..=hilim {
            if !p_flag[j] && s1[j] == s2[i] {
                t_flag[i] = true;
                p_flag[j] = true;
                common += 1;
                break;
            }
        }
    }
    if common == 0 {
        return 0.0;
    }
    let mut trans = 0usize;
    let mut k = 0usize;
    for i in 0..t_len {
        if t_flag[i] {
            let mut j = k;
            while j < p_len {
                if p_flag[j] {
                    k = j + 1;
                    break;
                }
                j += 1;
            }
            if s2[i] != s1[j] {
                trans += 1;
            }
        }
    }
    trans /= 2;
    let sim = (common as f64) / (p_len as f64)
        + (common as f64) / (t_len as f64)
        + ((common as f64) - (trans as f64)) / (common as f64);
    sim / 3.0
}

fn ref_jaro_winkler_similarity(s1: &[char], s2: &[char], prefix_weight: f64) -> f64 {
    let min_len = s1.len().min(s2.len());
    let max_prefix = min_len.min(4);
    let mut prefix = 0usize;
    while prefix < max_prefix && s1[prefix] == s2[prefix] {
        prefix += 1;
    }
    let sim = ref_jaro_similarity(s1, s2);
    if sim > 0.7 {
        sim + (prefix as f64) * prefix_weight * (1.0 - sim)
    } else {
        sim
    }
}

fn ref_indel_distance(s1: &[char], s2: &[char]) -> usize {
    ref_levenshtein(s1, s2, (1, 1, 2))
}

fn ref_ratio(s1: &[char], s2: &[char]) -> f64 {
    let maximum = s1.len() + s2.len();
    if maximum == 0 {
        return 100.0;
    }
    let dist = ref_indel_distance(s1, s2);
    (1.0 - (dist as f64) / (maximum as f64)) * 100.0
}

// ---------------------------------------------------------------------
// Levenshtein (uniform + weighted, cutoff variants, CachedLevenshtein).
// ---------------------------------------------------------------------

#[test]
fn levenshtein_matches_reference_across_lengths_and_weights() {
    let mut rng = Rng::new(0xF00D_CAFE_0001);
    let weight_sets: &[(usize, usize, usize)] = &[(1, 1, 1), (1, 2, 3), (3, 1, 2), (2, 2, 1)];
    for &len1 in LENGTHS {
        for &len2 in &[len1, len1.saturating_sub(3), len1 + 7] {
            for &alphabet in &[NARROW, WIDE_UNICODE] {
                let s1 = rng.string(len1, alphabet);
                let s2 = rng.string(len2, alphabet);
                for &w in weight_sets {
                    let table = LevenshteinWeightTable::new(w.0, w.1, w.2);
                    let expected = ref_levenshtein(&s1, &s2, w);
                    let got = levenshtein_distance(&s1, &s2, table, usize::MAX);
                    assert_eq!(got, expected, "levenshtein({len1},{len2}) weights={w:?}");

                    if expected > 0 {
                        let cutoff = expected - 1;
                        assert_eq!(
                            levenshtein_distance(&s1, &s2, table, cutoff),
                            cutoff + 1,
                            "cutoff below true distance should return cutoff+1 sentinel"
                        );
                    }
                    assert_eq!(levenshtein_distance(&s1, &s2, table, expected), expected);
                }

                let cached = CachedLevenshtein::new(&s1);
                let expected_uniform = ref_levenshtein(&s1, &s2, (1, 1, 1));
                assert_eq!(cached.distance(&s2, usize::MAX), expected_uniform);
                assert_eq!(cached.source(), s1.as_slice());
                let maximum = s1.len().max(s2.len());
                let expected_norm_sim = if maximum == 0 {
                    1.0
                } else {
                    1.0 - (expected_uniform as f64) / (maximum as f64)
                };
                assert!(
                    (cached.normalized_similarity(&s2, 0.0) - expected_norm_sim).abs() < 1e-9,
                    "len1={len1} len2={len2}"
                );
                let expected_norm_dist = if maximum == 0 {
                    0.0
                } else {
                    (expected_uniform as f64) / (maximum as f64)
                };
                assert!(
                    (cached.normalized_distance(&s2, 1.0) - expected_norm_dist).abs() < 1e-9,
                    "len1={len1} len2={len2}"
                );

                // Editops round-trip: applying the recovered ops to s1 must
                // reproduce s2 exactly, regardless of length class.
                let ops = cached.editops(&s2);
                let out = gr_rapidfuzz::edit_ops::editops_apply_vec(&s1, &s2, &ops);
                assert_eq!(out, s2, "editops round-trip len1={len1} len2={len2}");
            }
        }
    }
}

// ---------------------------------------------------------------------
// Hamming (pad true/false, similarity/normalized, editops, Cached, panic).
// ---------------------------------------------------------------------

#[test]
fn hamming_matches_reference_same_length_and_padded() {
    let mut rng = Rng::new(0xABCD_1234_5678);
    for &len in LENGTHS {
        for &alphabet in &[NARROW, WIDE_UNICODE] {
            let s1 = rng.string(len, alphabet);
            let s2 = rng.string(len, alphabet);
            let expected = ref_hamming_padded(&s1, &s2);
            assert_eq!(hamming_distance(&s1, &s2, false, usize::MAX), expected);
            assert_eq!(hamming_distance(&s1, &s2, true, usize::MAX), expected);

            let sim = hamming_similarity(&s1, &s2, false, 0);
            assert_eq!(sim, len.saturating_sub(expected));

            let norm_sim = hamming_normalized_similarity(&s1, &s2, false, 0.0);
            let expected_norm_sim = if len == 0 {
                1.0
            } else {
                1.0 - (expected as f64) / (len as f64)
            };
            assert!((norm_sim - expected_norm_sim).abs() < 1e-9);

            let norm_dist = hamming_normalized_distance(&s1, &s2, false, 1.0);
            let expected_norm_dist = if len == 0 {
                0.0
            } else {
                (expected as f64) / (len as f64)
            };
            assert!((norm_dist - expected_norm_dist).abs() < 1e-9);

            let cached = CachedHamming::new(&s1, false);
            assert_eq!(cached.distance(&s2, usize::MAX), expected);
            assert_eq!(cached.similarity(&s2, 0), sim);

            let ops = cached.editops(&s2, usize::MAX);
            let mismatches = ops
                .iter()
                .filter(|op| op.edit_type == gr_rapidfuzz::edit_ops::EditType::Replace)
                .count();
            assert_eq!(mismatches, expected, "editops Replace count == mismatches");
        }

        // Padded, differing lengths — the tail of the longer side counts as
        // mismatches (the `pad = true` path's whole reason to exist).
        let s1 = rng.string(len, NARROW);
        let extra = rng.next_usize(5) + 1;
        let s2 = rng.string(len + extra, NARROW);
        let expected = ref_hamming_padded(&s1, &s2);
        assert_eq!(hamming_distance(&s1, &s2, true, usize::MAX), expected);
        let cached = CachedHamming::new(&s1, true);
        assert_eq!(cached.distance(&s2, usize::MAX), expected);

        let ops = cached.editops(&s2, usize::MAX);
        let inserts = ops
            .iter()
            .filter(|op| op.edit_type == gr_rapidfuzz::edit_ops::EditType::Insert)
            .count();
        assert_eq!(inserts, extra, "pad tail must be Insert ops");
    }
}

#[test]
#[should_panic(expected = "not the same length")]
fn hamming_distance_without_pad_panics_on_length_mismatch() {
    let s1: Vec<char> = "abc".chars().collect();
    let s2: Vec<char> = "abcd".chars().collect();
    let _ = hamming_distance(&s1, &s2, false, usize::MAX);
}

// ---------------------------------------------------------------------
// Damerau-Levenshtein (true DPR — see the fix in distance/damerau_levenshtein.rs).
// ---------------------------------------------------------------------

#[test]
fn damerau_levenshtein_matches_true_dpr_not_osa() {
    // The upstream C++ test suite's own discriminating example (see
    // `modules/rapidfuzz-cpp/test/distance/tests-DamerauLevenshtein.cpp`): a
    // transposition immediately followed by another edit. OSA-style DP
    // (single *adjacent* transposition, no further edits touching it) gives
    // 3 for this pair; true unrestricted Damerau-Levenshtein gives 2.
    let s1: Vec<char> = "CA".chars().collect();
    let s2: Vec<char> = "ABC".chars().collect();
    assert_eq!(
        ref_damerau_levenshtein(&s1, &s2),
        2,
        "reference sanity check"
    );
    assert_eq!(damerau_levenshtein_distance(&s1, &s2, usize::MAX), 2);
    assert_eq!(
        osa_distance(&s1, &s2, usize::MAX),
        3,
        "OSA disagrees with DL here"
    );
}

#[test]
fn damerau_levenshtein_matches_reference_across_lengths() {
    let mut rng = Rng::new(0x5EED_5EED_5EED);
    for &len1 in LENGTHS {
        for &len2 in &[len1, len1.saturating_sub(2), len1 + 5] {
            for &alphabet in &[NARROW, WIDE_UNICODE] {
                let s1 = rng.string(len1, alphabet);
                let s2 = rng.string(len2, alphabet);
                let expected = ref_damerau_levenshtein(&s1, &s2);
                assert_eq!(
                    damerau_levenshtein_distance(&s1, &s2, usize::MAX),
                    expected,
                    "len1={len1} len2={len2}"
                );

                if expected > 0 {
                    let cutoff = expected - 1;
                    assert_eq!(damerau_levenshtein_distance(&s1, &s2, cutoff), cutoff + 1);
                }

                let cached = CachedDamerauLevenshtein::new(&s1);
                assert_eq!(cached.distance(&s2, usize::MAX), expected);
                let maximum = s1.len().max(s2.len());
                if maximum > 0 {
                    let expected_norm = (expected as f64) / (maximum as f64);
                    assert!((cached.normalized_distance(&s2, 1.0) - expected_norm).abs() < 1e-9);
                    assert!(
                        (cached.normalized_similarity(&s2, 0.0) - (1.0 - expected_norm)).abs()
                            < 1e-9
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// OSA.
// ---------------------------------------------------------------------

#[test]
fn osa_matches_reference_across_lengths() {
    let mut rng = Rng::new(0x0FA5_0FA5_0FA5);
    for &len1 in LENGTHS {
        for &len2 in &[len1, len1.saturating_sub(2), len1 + 5] {
            for &alphabet in &[NARROW, WIDE_UNICODE] {
                let s1 = rng.string(len1, alphabet);
                let s2 = rng.string(len2, alphabet);
                let expected = ref_osa(&s1, &s2);
                assert_eq!(
                    osa_distance(&s1, &s2, usize::MAX),
                    expected,
                    "len1={len1} len2={len2}"
                );

                if expected > 0 {
                    let cutoff = expected - 1;
                    assert_eq!(osa_distance(&s1, &s2, cutoff), cutoff + 1);
                }

                let cached = CachedOSA::new(&s1);
                assert_eq!(cached.distance(&s2, usize::MAX), expected);
                let maximum = s1.len().max(s2.len());
                if maximum > 0 {
                    let expected_norm_sim = 1.0 - (expected as f64) / (maximum as f64);
                    assert!(
                        (osa_normalized_similarity(&s1, &s2, 0.0) - expected_norm_sim).abs() < 1e-9
                    );
                    assert!(
                        (cached.normalized_similarity(&s2, 0.0) - expected_norm_sim).abs() < 1e-9
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Jaro / Jaro-Winkler across the word (<=64) / block (>64) boundary.
// ---------------------------------------------------------------------

#[test]
fn jaro_and_jaro_winkler_match_reference_short_and_long() {
    let mut rng = Rng::new(0x1234_5678_9ABC);
    let lens = [
        0usize, 1, 2, 3, 5, 13, 40, 63, 64, 65, 80, 100, 130, 200, 257, 300,
    ];
    for &len1 in &lens {
        for &len2 in &lens {
            for &alphabet in &[NARROW, WIDE_UNICODE] {
                let s1 = rng.string(len1, alphabet);
                let s2 = rng.string(len2, alphabet);

                let expected = ref_jaro_similarity(&s1, &s2);
                let got = jaro_similarity(&s1, &s2, 0.0);
                assert!(
                    (got - expected).abs() < 1e-9,
                    "jaro len1={len1} len2={len2} expected={expected} got={got}"
                );

                let cached = CachedJaro::new(&s1);
                let got_cached = cached.similarity(&s2, 0.0);
                assert!((got_cached - expected).abs() < 1e-9, "cached jaro mismatch");

                let expected_jw = ref_jaro_winkler_similarity(&s1, &s2, 0.1);
                let got_jw = jaro_winkler_similarity(&s1, &s2, 0.1, 0.0);
                assert!(
                    (got_jw - expected_jw).abs() < 1e-9,
                    "jaro_winkler len1={len1} len2={len2} expected={expected_jw} got={got_jw}"
                );

                let cached_jw = CachedJaroWinkler::new(&s1);
                let got_jw_cached = cached_jw.similarity_default(&s2, 0.0);
                assert!(
                    (got_jw_cached - expected_jw).abs() < 1e-9,
                    "cached jaro_winkler mismatch"
                );
                let got_jw_cached2 = cached_jw.similarity(&s2, 0.1, 0.0);
                assert!((got_jw_cached2 - expected_jw).abs() < 1e-9);
            }
        }
    }
}

/// The block path (`p.len() > 64 || t.len() > 64` after common-prefix
/// stripping) previously shipped as a stub that always returned all-zero
/// flag vectors, silently collapsing every such pair to `common_chars == 0`
/// (i.e. Jaro similarity `0.0` for any long, non-identical-prefixed pair).
/// This is a standalone regression pin for that fix: two 80-char strings
/// that share only their first character (so the common-prefix strip leaves
/// a 79-char remainder on both sides, forcing the block path) but are
/// otherwise identical must score very highly, not zero.
#[test]
fn jaro_long_strings_without_shared_prefix_are_not_forced_to_zero() {
    let tail: String = "abcdefghij".repeat(8); // 80 chars
    let s1: Vec<char> = format!("X{tail}").chars().collect();
    let s2: Vec<char> = format!("Y{tail}").chars().collect();
    assert!(s1.len() > 64 && s2.len() > 64);

    let expected = ref_jaro_similarity(&s1, &s2);
    assert!(
        expected > 0.9,
        "reference sanity check: expected={expected}"
    );

    let got = jaro_similarity(&s1, &s2, 0.0);
    assert!(
        (got - expected).abs() < 1e-9,
        "expected={expected} got={got} (bug would give ~0.0)"
    );
}

// ---------------------------------------------------------------------
// Indel / ratio across the LCSseq word-count boundaries (mbleven <5,
// unroll 1..=8 words i.e. 65..=512 chars, and the >512 blockwise fallback).
// ---------------------------------------------------------------------

#[test]
fn indel_and_ratio_match_reference_across_lcs_seq_word_boundaries() {
    let mut rng = Rng::new(0x0BAD_F00D_0BAD);
    let boundary_lens = [
        0usize, 1, 2, 3, 4, 63, 64, 65, 127, 128, 129, 191, 192, 193, 255, 256, 257, 319, 320, 384,
        448, 511, 512, 513, 600,
    ];
    for &len1 in &boundary_lens {
        for &len2 in &[len1, len1 + 7] {
            let s1 = rng.string(len1, WIDE_UNICODE);
            let s2 = rng.string(len2, WIDE_UNICODE);

            let expected_dist = ref_indel_distance(&s1, &s2);
            assert_eq!(
                indel_distance(&s1, &s2, usize::MAX),
                expected_dist,
                "len1={len1} len2={len2}"
            );

            let expected_ratio = ref_ratio(&s1, &s2);
            let got_ratio = ratio(&s1, &s2);
            assert!(
                (got_ratio - expected_ratio).abs() < 1e-6,
                "len1={len1} len2={len2} expected={expected_ratio} got={got_ratio}"
            );

            let cached = CachedRatio::new(&s1);
            let got_cached_ratio = cached.similarity(&s2);
            assert!((got_cached_ratio - expected_ratio).abs() < 1e-6);

            if expected_dist > 0 {
                let cutoff = expected_dist - 1;
                assert_eq!(indel_distance(&s1, &s2, cutoff), cutoff + 1);
            }
            assert_eq!(indel_distance(&s1, &s2, expected_dist), expected_dist);
        }
    }
}

/// Forces the mbleven2018 small-`max_misses` path (`max_misses < 5`) for
/// strings that are themselves long — the mbleven table lookup is normally
/// only reachable for short strings under a score_cutoff of 0, since
/// `ratio()` always calls `indel_distance` with an effectively-zero LCS
/// cutoff. Passing a tight explicit `score_cutoff` close to the true
/// distance narrows `max_misses` regardless of string length.
#[test]
fn indel_distance_hits_mbleven_path_for_long_near_identical_strings() {
    let base: Vec<char> = "abcdefghij".repeat(5).chars().collect(); // 50 chars
    let mut one_sub = base.clone();
    one_sub[25] = if one_sub[25] == 'x' { 'y' } else { 'x' };
    // Equal-length strings differing in exactly one position have an Indel
    // (insert/delete-only) distance of exactly 2 (one delete + one insert).
    let expected = ref_indel_distance(&base, &one_sub);
    assert_eq!(expected, 2);
    assert_eq!(indel_distance(&base, &one_sub, 2), 2);
    // A too-tight cutoff (max_misses collapses to 2, hitting the mbleven
    // table) must still report the sentinel correctly.
    assert_eq!(indel_distance(&base, &one_sub, 1), 2);
    assert_eq!(indel_distance(&base, &one_sub, 0), 1);
}
