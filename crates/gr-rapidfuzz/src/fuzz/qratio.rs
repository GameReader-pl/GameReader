//! `fuzz::qratio` — just `ratio(s1, s2)`.

use crate::details::pattern_match_vector::ToKey;
use crate::fuzz::ratio::ratio;

/// `qratio(s1, s2)` — returns `0.0..=100.0`.
pub fn qratio<T: Copy + PartialEq + ToKey>(s1: &[T], s2: &[T]) -> f64 {
    ratio(s1, s2)
}

/// Cached `qratio`.
#[derive(Clone)]
pub struct CachedQRatio<T: Copy + PartialEq + ToKey> {
    cached_ratio: crate::fuzz::ratio::CachedRatio<T>,
    s1: Vec<T>,
}

impl<T: Copy + PartialEq + ToKey> CachedQRatio<T> {
    pub fn new(s1: &[T]) -> Self {
        Self {
            cached_ratio: crate::fuzz::ratio::CachedRatio::new(s1),
            s1: s1.to_vec(),
        }
    }

    pub fn similarity(&self, s2: &[T]) -> f64 {
        // No early-return here: the free `qratio` function has none either
        // (it just delegates straight to `ratio`), and `ratio` /
        // `indel_normalized_similarity` already special-case empty inputs
        // correctly — including "both empty", which is `100.0`, not `0.0`.
        // A previous version special-cased *any* empty side to `0.0`,
        // silently disagreeing with `qratio(&[], &[])` (which is `100.0`).
        self.cached_ratio.similarity(s2)
    }
}
