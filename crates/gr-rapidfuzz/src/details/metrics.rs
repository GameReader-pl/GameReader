//! Metric base helpers — provides the `distance` / `similarity` /
//! `normalized_*` free functions and the `Cached*` structs that each algorithm
//! in `distance::*` and `fuzz::*` builds on. Mirrors the C++
//! `DistanceBase` / `SimilarityBase` / `NormalizedMetricBase` template
//! hierarchy and the matching `Cached*Base` variants.
//!
//! Rust does not have CRTP, so each metric is a concrete struct that
//! implements a small trait (`DistanceMetric` / `SimilarityMetric`). The
//! `CachedXxx::distance` etc. methods delegate to the trait so the public
//! API matches the C++ shape.

use crate::common::norm_sim_to_norm_dist;

/// `DistanceMetric` is implemented by every metric whose result is a
/// non-negative integer (Levenshtein, Hamming, Indel, …). `maximum` and
/// `_distance` mirror the C++ `DistanceBase` hooks.
pub trait DistanceMetric: Sized {
    type Input: Copy;
    fn maximum(s1: &[Self::Input], s2: &[Self::Input]) -> usize;
    fn distance(s1: &[Self::Input], s2: &[Self::Input], score_cutoff: usize) -> usize;
}

/// `SimilarityMetric` is implemented by metrics that expose a
/// `maximum() - distance()` similarity (LCSseq, …).
pub trait SimilarityMetric: Sized {
    type Input: Copy;
    fn maximum(s1: &[Self::Input], s2: &[Self::Input]) -> usize;
    fn similarity(s1: &[Self::Input], s2: &[Self::Input], score_cutoff: usize) -> usize;
}

/// `DistanceMetric::normalized_distance` — port of
/// `NormalizedMetricBase::_normalized_distance`.
pub fn normalized_distance<M: DistanceMetric>(
    s1: &[M::Input],
    s2: &[M::Input],
    score_cutoff: f64,
) -> f64 {
    let maximum = M::maximum(s1, s2);
    let cutoff_distance = (f64::ceil((maximum as f64) * score_cutoff) as usize).min(maximum);
    let dist = M::distance(s1, s2, cutoff_distance);
    let norm_dist = if maximum != 0 {
        (dist as f64) / (maximum as f64)
    } else {
        0.0
    };
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

/// `DistanceMetric::normalized_similarity` — `1 - normalized_distance` with
/// the same cutoff handling as the C++ base.
pub fn normalized_similarity<M: DistanceMetric>(
    s1: &[M::Input],
    s2: &[M::Input],
    score_cutoff: f64,
) -> f64 {
    let cutoff_score = norm_sim_to_norm_dist(score_cutoff);
    let norm_dist = normalized_distance::<M>(s1, s2, cutoff_score);
    let norm_sim = 1.0 - norm_dist;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

/// `SimilarityMetric::distance` — mirrors `SimilarityBase::_distance` (cutoff
/// is interpreted as a similarity cutoff and inverted into a distance
/// cutoff).
pub fn distance_from_similarity<M: SimilarityMetric>(
    s1: &[M::Input],
    s2: &[M::Input],
    score_cutoff: usize,
) -> usize {
    let maximum = M::maximum(s1, s2);
    let cutoff_similarity = maximum.saturating_sub(score_cutoff);
    let sim = M::similarity(s1, s2, cutoff_similarity);
    let dist = maximum - sim;
    apply_distance_cutoff_f64(
        dist as f64,
        if score_cutoff == 0 {
            0.0
        } else {
            (score_cutoff as f64) / (maximum as f64)
        },
    )
    .min(usize::MAX as f64) as usize
}

#[inline]
fn apply_distance_cutoff_f64(score: f64, score_cutoff: f64) -> f64 {
    if score <= score_cutoff {
        score
    } else {
        1.0
    }
}

/// `SimilarityMetric::normalized_similarity` — convert the cutoff to a
/// distance cutoff, run `_similarity` with the inverted cutoff, return
/// `1 - normalized_distance`.
pub fn normalized_similarity_similarity<M: SimilarityMetric>(
    s1: &[M::Input],
    s2: &[M::Input],
    score_cutoff: f64,
) -> f64 {
    let cutoff_score = norm_sim_to_norm_dist(score_cutoff);
    let norm_dist = normalized_distance_similarity::<M>(s1, s2, cutoff_score);
    let norm_sim = 1.0 - norm_dist;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

pub fn normalized_distance_similarity<M: SimilarityMetric>(
    s1: &[M::Input],
    s2: &[M::Input],
    score_cutoff: f64,
) -> f64 {
    let maximum = M::maximum(s1, s2);
    let cutoff_distance = (f64::ceil((maximum as f64) * score_cutoff) as usize).min(maximum);
    let sim = M::similarity(s1, s2, maximum - cutoff_distance);
    let dist = maximum - sim;
    let norm_dist = if maximum != 0 {
        (dist as f64) / (maximum as f64)
    } else {
        0.0
    };
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

// Re-export `ShiftedBitMatrix` and `BitMatrix` for callers that need them.
// These are pure-data structures with no behaviour — see `metrics::matrix`.
pub use self::matrix::{BitMatrix, BitMatrixView, ShiftedBitMatrix};

mod matrix {
    //! `BitMatrix<T>` and `ShiftedBitMatrix<T>` — port of the C++
    //! `BitMatrix` / `ShiftedBitMatrix`. The shifted variant stores a
    //! per-row offset so the bit-parallel algorithm can record matrix rows
    //! on a sliding band without copying data around.

    #[derive(Clone, Debug)]
    pub struct BitMatrix<T> {
        rows: usize,
        cols: usize,
        data: Vec<T>,
    }

    impl<T: Copy + Default> BitMatrix<T> {
        pub fn new(rows: usize, cols: usize, init: T) -> Self {
            Self {
                rows,
                cols,
                data: vec![init; rows * cols],
            }
        }
    }

    impl<T> BitMatrix<T> {
        #[inline]
        pub fn rows(&self) -> usize {
            self.rows
        }

        #[inline]
        pub fn cols(&self) -> usize {
            self.cols
        }

        #[inline]
        pub fn row(&self, row: usize) -> &[T] {
            let begin = row * self.cols;
            &self.data[begin..begin + self.cols]
        }

        #[inline]
        pub fn row_mut(&mut self, row: usize) -> &mut [T] {
            let begin = row * self.cols;
            &mut self.data[begin..begin + self.cols]
        }
    }

    #[derive(Clone, Debug)]
    pub struct BitMatrixView<'a, T> {
        data: &'a [T],
        _cols: usize,
    }

    impl<'a, T> BitMatrixView<'a, T> {
        pub fn new(data: &'a [T], cols: usize) -> Self {
            Self { data, _cols: cols }
        }

        #[inline]
        pub fn get(&self, col: usize) -> &T {
            &self.data[col]
        }
    }

    #[derive(Clone, Debug)]
    pub struct ShiftedBitMatrix<T> {
        matrix: BitMatrix<T>,
        offsets: Vec<i64>,
    }

    impl<T: Copy + Default + std::ops::Shl<usize, Output = T>> ShiftedBitMatrix<T> {
        pub fn new(rows: usize, cols: usize, init: T) -> Self {
            Self {
                matrix: BitMatrix::new(rows, cols, init),
                offsets: vec![0i64; rows],
            }
        }

        pub fn set_offset(&mut self, row: usize, offset: i64) {
            self.offsets[row] = offset;
        }

        #[inline]
        pub fn test_bit(&self, row: usize, col: usize, default: bool) -> bool
        where
            T: std::ops::BitAnd<Output = T> + From<u8> + PartialEq,
        {
            let offset = self.offsets[row];
            let col = if offset < 0 {
                col + (-offset) as usize
            } else if col >= offset as usize {
                col - offset as usize
            } else {
                return default;
            };
            let word_size = std::mem::size_of::<T>() * 8;
            let word = col / word_size;
            let mask = T::from(1u8) << (col % word_size);
            let v = self.matrix.row(row)[word] & mask;
            v != T::from(0u8)
        }

        #[inline]
        pub fn row(&self, row: usize) -> &[T] {
            self.matrix.row(row)
        }

        #[inline]
        pub fn row_mut(&mut self, row: usize) -> &mut [T] {
            self.matrix.row_mut(row)
        }
    }
}
