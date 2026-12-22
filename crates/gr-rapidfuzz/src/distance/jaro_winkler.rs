//! `JaroWinkler` similarity — `Jaro + prefix_boost * (1 - jaro)` capped at 1.
//! Mirrors the C++ `JaroWinkler_impl.hpp`. The default `prefix_weight = 0.1`,
//! and the prefix bonus only applies to matches within the first 4 chars.

use crate::details::pattern_match_vector::ToKey;
use crate::distance::jaro::jaro_similarity;

/// Default prefix weight used by Jaro-Winkler.
pub const DEFAULT_PREFIX_WEIGHT: f64 = 0.1;

/// Jaro-Winkler similarity.
pub fn jaro_winkler_similarity<T: Copy + PartialEq + ToKey>(
    s1: &[T],
    s2: &[T],
    prefix_weight: f64,
    score_cutoff: f64,
) -> f64 {
    let p_len = s1.len();
    let t_len = s2.len();
    let min_len = p_len.min(t_len);
    let max_prefix = min_len.min(4);
    let mut prefix = 0usize;
    while prefix < max_prefix {
        if s1[prefix] != s2[prefix] {
            break;
        }
        prefix += 1;
    }

    let mut jaro_score_cutoff = score_cutoff;
    if jaro_score_cutoff > 0.7 {
        let prefix_sim = (prefix as f64) * prefix_weight;
        if prefix_sim >= 1.0 {
            jaro_score_cutoff = 0.7;
        } else {
            jaro_score_cutoff = (0.7f64).max((prefix_sim - jaro_score_cutoff) / (prefix_sim - 1.0));
        }
    }

    let sim = jaro_similarity(s1, s2, jaro_score_cutoff);
    let sim = if sim > 0.7 {
        let boosted = sim + (prefix as f64) * prefix_weight * (1.0 - sim);
        if boosted > 1.0 {
            1.0
        } else {
            boosted
        }
    } else {
        sim
    };
    if sim >= score_cutoff {
        sim
    } else {
        0.0
    }
}

/// Cached Jaro-Winkler scorer.
#[derive(Clone)]
pub struct CachedJaroWinkler<T: Copy> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq + ToKey> CachedJaroWinkler<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn similarity(&self, s2: &[T], prefix_weight: f64, score_cutoff: f64) -> f64 {
        jaro_winkler_similarity(&self.s1, s2, prefix_weight, score_cutoff)
    }

    pub fn similarity_default(&self, s2: &[T], score_cutoff: f64) -> f64 {
        jaro_winkler_similarity(&self.s1, s2, DEFAULT_PREFIX_WEIGHT, score_cutoff)
    }
}
