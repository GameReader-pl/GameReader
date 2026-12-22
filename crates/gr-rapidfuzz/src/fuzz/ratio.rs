//! `fuzz::ratio` — Indel ratio in the C++ 0..100 scale. `CachedRatio` reuses
//! the source's `CachedIndel` so repeated lookups against many candidates
//! share the same PMV / BlockPMV.

use crate::details::pattern_match_vector::ToKey;
use crate::distance::indel::indel_normalized_similarity;
use crate::distance::CachedIndel;

/// `ratio(s1, s2)` — returns `0.0..=100.0`.
pub fn ratio<T: Copy + PartialEq + ToKey>(s1: &[T], s2: &[T]) -> f64 {
    let norm = indel_normalized_similarity(s1, s2, 0.0);
    norm * 100.0
}

/// Cached `ratio`. The source is stored once and the `CachedIndel` is reused
/// across calls.
#[derive(Clone)]
pub struct CachedRatio<T: Copy + PartialEq + ToKey> {
    pub(crate) cached_indel: CachedIndel<T>,
}

impl<T: Copy + PartialEq + ToKey> CachedRatio<T> {
    pub fn new(s1: &[T]) -> Self {
        Self {
            cached_indel: CachedIndel::new(s1),
        }
    }

    pub fn similarity(&self, s2: &[T]) -> f64 {
        let norm = self.cached_indel.normalized_similarity(s2, 0.0);
        norm * 100.0
    }

    pub fn source(&self) -> &[T] {
        self.cached_indel.source()
    }
}
