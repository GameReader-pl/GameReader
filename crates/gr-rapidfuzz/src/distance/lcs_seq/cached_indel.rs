use crate::details::pattern_match_vector::ToKey;
use crate::edit_ops::Editops;

use super::CachedLCSseq;

/// Indel scorer sharing one source and its precomputed LCS patterns across candidates.
#[derive(Clone)]
pub struct CachedIndel<T: Copy> {
    cached_lcs: CachedLCSseq<T>,
}

impl<T: Copy + PartialEq + ToKey> CachedIndel<T> {
    pub fn new(s1: &[T]) -> Self {
        Self {
            cached_lcs: CachedLCSseq::new(s1),
        }
    }

    pub fn source(&self) -> &[T] {
        self.cached_lcs.source()
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        let maximum = self.source().len() + s2.len();
        let distance = maximum - 2 * self.cached_lcs.similarity(s2, 0);
        distance.min(score_cutoff.saturating_add(1))
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        2 * self.cached_lcs.similarity(s2, score_cutoff.div_ceil(2))
    }

    fn distance_fraction(&self, s2: &[T]) -> f64 {
        let maximum = self.source().len() + s2.len();
        if maximum == 0 {
            return 0.0;
        }
        self.distance(s2, maximum) as f64 / maximum as f64
    }

    pub fn normalized_distance(&self, s2: &[T], score_cutoff: f64) -> f64 {
        let distance = self.distance_fraction(s2);
        if distance <= score_cutoff {
            distance
        } else {
            1.0
        }
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        // Keep the free scorer's subtraction order for exact floating-point ties.
        let similarity = 1.0 - self.distance_fraction(s2);
        if similarity >= score_cutoff {
            similarity
        } else {
            0.0
        }
    }

    pub fn editops(&self, s2: &[T]) -> Editops {
        super::lcs_seq_editops(self.source(), s2)
    }
}
