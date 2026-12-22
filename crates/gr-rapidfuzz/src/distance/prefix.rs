//! `Prefix` distance — number of chars that match from the start of both
//! inputs (up to `min(len1, len2)`).

use crate::details::remove_common_prefix;

/// Number of leading matching characters (the C++ `prefix_distance`).
#[inline]
pub fn prefix_distance<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let mut s1 = s1;
    let mut s2 = s2;
    let prefix = remove_common_prefix(&mut s1, &mut s2);
    // The C++ uses `pref <= score_cutoff ? pref : score_cutoff + 1`.
    if prefix <= score_cutoff {
        prefix
    } else {
        score_cutoff.saturating_add(1)
    }
}

/// Prefix similarity — the raw leading-match count itself, gated by
/// `score_cutoff`. Mirrors the C++ `Prefix::_similarity` (a
/// `SimilarityBase`, not a derived-from-distance value): there is no
/// separate "distance" primitive upstream at all, so `maximum -
/// prefix_distance(...)` (a previous version of this function) is not a
/// meaningful similarity — for a *small* prefix match (little similarity)
/// it computes a *large* value, e.g. `prefix_similarity("helloworld",
/// "zzz", 0)` returned `10` (no overlap at all) instead of `0`.
#[inline]
pub fn prefix_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let mut s1 = s1;
    let mut s2 = s2;
    let prefix = remove_common_prefix(&mut s1, &mut s2);
    if prefix >= score_cutoff {
        prefix
    } else {
        0
    }
}

/// Normalised prefix similarity — `sim / max(0, min(len1, len2))`.
pub fn prefix_normalized_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    let maximum = s1.len().min(s2.len()) as f64;
    if maximum == 0.0 {
        return if s1.is_empty() && s2.is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let sim = prefix_similarity(s1, s2, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

/// Cached prefix scorer — holds the source once so subsequent lookups only
/// walk `s2`.
#[derive(Clone, Debug)]
pub struct CachedPrefix<T: PartialEq> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq> CachedPrefix<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        prefix_distance(&self.s1, s2, score_cutoff)
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        prefix_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        prefix_normalized_similarity(&self.s1, s2, score_cutoff)
    }
}
