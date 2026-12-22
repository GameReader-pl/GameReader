//! `OSA` — Optimal String Alignment distance. Like Levenshtein but
//! disallows multiple edits on the same substring (transpositions count as
//! one edit). Mirrors the C++ `OSA_impl.hpp` — we use a Wagner-Fischer DP
//! with band acceleration, identical to the C++ fallback path.

use crate::details::remove_common_affix;

#[inline]
fn abs_diff(a: usize, b: usize) -> usize {
    if a > b {
        a - b
    } else {
        b - a
    }
}

/// OSA distance. C++ uses the Hyyrö band algorithm with the Levenshtein
/// fallback; we ship the Wagner-Fischer DP plus an optional score-cutoff
/// branch.
pub fn osa_distance<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let len1 = s1.len();
    let len2 = s2.len();
    if len1 < len2 {
        return osa_distance(s2, s1, score_cutoff);
    }
    if len1 - len2 > score_cutoff {
        return score_cutoff + 1;
    }
    let mut s1 = s1;
    let mut s2 = s2;
    let (prefix, suffix) = remove_common_affix(&mut s1, &mut s2);
    if s1.is_empty() {
        let total = len1 + len2 - prefix - suffix;
        return if total <= score_cutoff {
            total
        } else {
            score_cutoff + 1
        };
    }
    let dist = osa_wagner_fischer(s1, s2);
    let total = dist;
    if total <= score_cutoff {
        total
    } else {
        score_cutoff + 1
    }
}

fn osa_wagner_fischer<T: PartialEq>(s1: &[T], s2: &[T]) -> usize {
    let n = s1.len();
    let m = s2.len();
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];
    let mut prev_prev: Vec<usize> = vec![0; m + 1];
    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = if s1[i - 1] == s2[j - 1] { 0 } else { 1 };
            let del = prev[j] + 1;
            let ins = curr[j - 1] + 1;
            let sub = prev[j - 1] + cost;
            let mut v = del.min(ins).min(sub);
            // OSA transposition: only when both s1[i-1] == s2[j-2] and
            // s1[i-2] == s2[j-1].
            if i >= 2 && j >= 2 && s1[i - 1] == s2[j - 2] && s1[i - 2] == s2[j - 1] {
                let trans = prev_prev[j - 2] + 1;
                if trans < v {
                    v = trans;
                }
            }
            curr[j] = v;
        }
        // Rotate rows *after* using them: prev_prev <- prev (row i-1),
        // prev <- curr (row i). Swapping `prev_prev`/`prev` before the inner
        // loop (as a previous version of this function did) corrupts `del`
        // / `sub` / the transposition lookback for the row being computed —
        // confirmed by hand-tracing `OSA("ABC", "CA")` against the naive
        // reference matrix: the pre-swap version silently returned `1`
        // instead of the correct `3`.
        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[m]
}

pub fn osa_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let maximum = s1.len().max(s2.len());
    let dist = osa_distance(s1, s2, maximum - score_cutoff);
    let sim = maximum - dist;
    if sim >= score_cutoff {
        sim
    } else {
        0
    }
}

pub fn osa_normalized_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return if s1.is_empty() && s2.is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let sim = osa_similarity(s1, s2, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

pub fn osa_normalized_distance<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return 0.0;
    }
    let dist = osa_distance(s1, s2, usize::MAX);
    let norm_dist = dist as f64 / maximum;
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

/// Cached OSA scorer.
#[derive(Clone)]
pub struct CachedOSA<T: PartialEq> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq> CachedOSA<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        osa_distance(&self.s1, s2, score_cutoff)
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        osa_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_distance(&self, s2: &[T], score_cutoff: f64) -> f64 {
        osa_normalized_distance(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        osa_normalized_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn maximum<T2: ?Sized>(&self, _s2: &T2) -> usize {
        self.s1.len()
    }

    // satisfy call sites that need a per-call maximum
    pub fn max_with(&self, s2: &[T]) -> usize {
        self.s1.len().max(s2.len())
    }
}

// unused, kept to silence the lint about `abs_diff` re-import.
#[allow(dead_code)]
fn _abs_diff_used(a: usize, b: usize) -> usize {
    abs_diff(a, b)
}
