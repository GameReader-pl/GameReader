//! `Damerau-Levenshtein` distance — Levenshtein plus transposition, but
//! (unlike OSA) allowing a transposed pair to participate in further edits
//! (i.e. it's a true edit distance under the DL definition). Uses the
//! Lowrance-Wagner / DPR algorithm with the `GrowingHashmap` transposition
//! table from `details::growing_hashmap`.

use crate::details::growing_hashmap::GrowingHashmap;
use crate::details::pattern_match_vector::ToKey;
use crate::details::remove_common_affix;

/// Public Damerau-Levenshtein distance.
pub fn damerau_levenshtein_distance<
    T: Copy + PartialEq + ToKey + std::cmp::Eq + std::hash::Hash,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize {
    let len1 = s1.len();
    let len2 = s2.len();
    if len1 == 0 {
        return if len2 <= score_cutoff {
            len2
        } else {
            score_cutoff + 1
        };
    }
    if len2 == 0 {
        return if len1 <= score_cutoff {
            len1
        } else {
            score_cutoff + 1
        };
    }
    if abs_diff(len1, len2) > score_cutoff {
        return score_cutoff + 1;
    }

    let mut s1 = s1;
    let mut s2 = s2;
    let (prefix, suffix) = remove_common_affix(&mut s1, &mut s2);
    if s1.is_empty() || s2.is_empty() {
        let total = s1.len() + s2.len();
        if total <= score_cutoff {
            return total;
        }
        return score_cutoff + 1;
    }

    let dist = damerau_levenshtein_dpr(s1, s2);
    let _ = (prefix, suffix);
    if dist <= score_cutoff {
        dist
    } else {
        score_cutoff + 1
    }
}

#[inline]
fn abs_diff(a: usize, b: usize) -> usize {
    if a > b {
        a - b
    } else {
        b - a
    }
}

/// True (unrestricted) Damerau-Levenshtein via the Lowrance-Wagner / DPR
/// algorithm — port of the C++ `damerau_levenshtein_matrix` in
/// `rapidfuzz_reference/DamerauLevenshtein.hpp`. Unlike the OSA-style
/// single-adjacent-transposition DP (see `distance::osa`), this allows a
/// transposed pair to participate in further edits, which is what makes it a
/// true edit distance under the DL definition (e.g. `DL("CA", "ABC") == 2`,
/// while the OSA-style DP for the same pair gives `3`).
///
/// `da` tracks, for each character of `s1`, the most recent row (1-indexed)
/// at which it was seen — this is exactly what `GrowingHashmap` is for
/// elsewhere in the crate (Damerau transposition tables), so this is real
/// (non-synthetic) usage of it.
fn damerau_levenshtein_dpr<T: Copy + PartialEq + Eq + std::hash::Hash>(
    s1: &[T],
    s2: &[T],
) -> usize {
    let len1 = s1.len();
    let len2 = s2.len();
    let infinite = len1 + len2;
    let cols = len2 + 2;
    let idx = |i: usize, j: usize| i * cols + j;
    let mut m = vec![0usize; (len1 + 2) * cols];
    let mut da: GrowingHashmap<T, usize> = GrowingHashmap::new();

    m[idx(0, 0)] = infinite;
    for i in 0..=len1 {
        m[idx(i + 1, 0)] = infinite;
        m[idx(i + 1, 1)] = i;
    }
    for j in 0..=len2 {
        m[idx(0, j + 1)] = infinite;
        m[idx(1, j + 1)] = j;
    }

    for pos1 in 0..len1 {
        let mut db = 0usize;
        for pos2 in 0..len2 {
            let i1 = da.get(s2[pos2]).unwrap_or(0);
            let j1 = db;
            let mut cost = 1usize;
            if s1[pos1] == s2[pos2] {
                cost = 0;
                db = pos2 + 1;
            }
            let a = m[idx(pos1 + 1, pos2 + 1)] + cost;
            let b = m[idx(pos1 + 2, pos2 + 1)] + 1;
            let c = m[idx(pos1 + 1, pos2 + 2)] + 1;
            let d = m[idx(i1, j1)] + (pos1 - i1) + 1 + (pos2 - j1);
            m[idx(pos1 + 2, pos2 + 2)] = a.min(b).min(c).min(d);
        }
        *da.get_mut(s1[pos1]) = pos1 + 1;
    }

    m[idx(len1 + 1, len2 + 1)]
}

pub fn damerau_levenshtein_similarity<
    T: Copy + PartialEq + ToKey + std::cmp::Eq + std::hash::Hash,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize {
    let maximum = s1.len().max(s2.len());
    let dist = damerau_levenshtein_distance(s1, s2, maximum - score_cutoff);
    let sim = maximum - dist;
    if sim >= score_cutoff {
        sim
    } else {
        0
    }
}

pub fn damerau_levenshtein_normalized_similarity<
    T: Copy + PartialEq + ToKey + std::cmp::Eq + std::hash::Hash,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: f64,
) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return if s1.is_empty() && s2.is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let sim = damerau_levenshtein_similarity(s1, s2, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

pub fn damerau_levenshtein_normalized_distance<
    T: Copy + PartialEq + ToKey + std::cmp::Eq + std::hash::Hash,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: f64,
) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return 0.0;
    }
    let dist = damerau_levenshtein_distance(s1, s2, usize::MAX);
    let norm_dist = dist as f64 / maximum;
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

/// Cached Damerau-Levenshtein scorer.
#[derive(Clone)]
pub struct CachedDamerauLevenshtein<T: PartialEq + Copy> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq + ToKey + std::cmp::Eq + std::hash::Hash> CachedDamerauLevenshtein<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        damerau_levenshtein_distance(&self.s1, s2, score_cutoff)
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        damerau_levenshtein_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_distance(&self, s2: &[T], score_cutoff: f64) -> f64 {
        damerau_levenshtein_normalized_distance(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        damerau_levenshtein_normalized_similarity(&self.s1, s2, score_cutoff)
    }
}
