//! `Postfix` distance — number of chars that match from the end of both
//! inputs (up to `min(len1, len2)`).

use crate::details::remove_common_suffix;

/// Number of trailing matching characters (the C++ `postfix_distance`).
#[inline]
pub fn postfix_distance<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let mut s1 = s1;
    let mut s2 = s2;
    let suffix = remove_common_suffix(&mut s1, &mut s2);
    // Mirrors `prefix_distance`'s cutoff convention: report the raw count
    // while it's within the cutoff budget, otherwise saturate to the
    // `cutoff + 1` sentinel. A previous version inverted the comparison
    // (`suffix >= score_cutoff`) and used a non-saturating `+ 1`, which both
    // reported the wrong value for any non-trivial cutoff *and* panicked on
    // overflow for the common `score_cutoff = usize::MAX` ("no cutoff")
    // call pattern.
    if suffix <= score_cutoff {
        suffix
    } else {
        score_cutoff.saturating_add(1)
    }
}

/// Postfix similarity — the raw trailing-match count itself, gated by
/// `score_cutoff`. Mirrors the real C++ `Postfix::_similarity` (a
/// `SimilarityBase`, not a value derived from any "distance" primitive —
/// upstream has none). See `prefix_similarity` for the same fix and why
/// `maximum - postfix_distance(...)` (a previous version of this function)
/// is backwards: a *small* match count would produce a *large* "similarity".
#[inline]
pub fn postfix_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let mut s1 = s1;
    let mut s2 = s2;
    let suffix = remove_common_suffix(&mut s1, &mut s2);
    if suffix >= score_cutoff {
        suffix
    } else {
        0
    }
}

/// Normalised postfix similarity.
pub fn postfix_normalized_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    let maximum = s1.len().min(s2.len()) as f64;
    if maximum == 0.0 {
        return if s1.is_empty() && s2.is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let sim = postfix_similarity(s1, s2, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

/// Cached postfix scorer.
#[derive(Clone, Debug)]
pub struct CachedPostfix<T: PartialEq> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq> CachedPostfix<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        postfix_distance(&self.s1, s2, score_cutoff)
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        postfix_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        postfix_normalized_similarity(&self.s1, s2, score_cutoff)
    }
}
