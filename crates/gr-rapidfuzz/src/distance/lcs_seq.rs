//! `LCSseq` — longest common subsequence similarity. Implementation mirrors
//! the C++ `LCSseq_impl.hpp` (Hyyrö's bit-parallel algorithm + the mbleven
//! short-string path). LCSseq is the building block for `Indel` distance.
//!
//! The Rust port follows the same path:
//! 1. Trim the common affix (`remove_common_affix`).
//! 2. For `max_misses < 5`, run the mbleven2018 small-string path.
//! 3. For longer strings, fall back to the Hyyrö bit-parallel LCS.

use crate::common::{popcount, LevenshteinWeightTable};
use crate::details::pattern_match_vector::{BlockPatternMatchVector, PatternMatchVector};
use crate::details::remove_common_affix;

mod cached_indel;
pub use cached_indel::CachedIndel;

/// Cached LCSseq similarity with one precomputed pattern per 64 source characters.
#[derive(Clone)]
pub struct CachedLCSseq<T: Copy> {
    s1: Vec<T>,
    patterns: Box<[PatternMatchVector]>,
}

impl<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey> CachedLCSseq<T> {
    pub fn new(s1: &[T]) -> Self {
        // A separate table per word bounds the number of distinct wide keys in
        // each fixed-size map, even for long, multilingual source strings.
        Self {
            s1: s1.to_vec(),
            patterns: s1.chunks(64).map(PatternMatchVector::from_slice).collect(),
        }
    }

    pub fn source(&self) -> &[T] {
        &self.s1
    }

    /// LCSseq similarity (`>= score_cutoff`, else 0).
    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        if score_cutoff > self.s1.len().min(s2.len()) {
            return 0;
        }
        match self.patterns.as_ref() {
            [] => 0,
            [word] => lcs_unroll::<1, _, _>(word, &self.s1, s2, score_cutoff),
            _ => longest_common_subsequence(&self.patterns, &self.s1, s2, score_cutoff),
        }
    }
}

/// Free LCSseq similarity (used by `Indel`).
pub fn lcs_seq_similarity<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey>(
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize {
    if s1.is_empty() {
        return 0;
    }
    let len1 = s1.len();
    let len2 = s2.len();
    if score_cutoff > len1 || score_cutoff > len2 {
        return 0;
    }
    let max_misses = len1 + len2 - 2 * score_cutoff;
    if max_misses == 0 || (max_misses == 1 && len1 == len2) {
        return if s1 == s2 { len1 } else { 0 };
    }
    if max_misses < abs_diff(len1, len2) {
        return 0;
    }

    // Trim common affix first — LCSseq is invariant under leading/trailing
    // matches.
    let mut s1 = s1;
    let mut s2 = s2;
    let (prefix_len, suffix_len) = remove_common_affix(&mut s1, &mut s2);
    let mut lcs_sim = prefix_len + suffix_len;
    if s1.is_empty() || s2.is_empty() {
        return if lcs_sim >= score_cutoff { lcs_sim } else { 0 };
    }
    let adjusted_cutoff = score_cutoff.saturating_sub(lcs_sim);
    if max_misses < 5 {
        // mbleven2018 small-string path.
        let cur = lcs_mbleven2018(s1, s2, adjusted_cutoff);
        lcs_sim += cur;
    } else {
        let cur = if len1 <= 64 {
            longest_common_subsequence(&PatternMatchVector::from_slice(s1), s1, s2, adjusted_cutoff)
        } else {
            longest_common_subsequence(
                &BlockPatternMatchVector::from_slice(s1),
                s1,
                s2,
                adjusted_cutoff,
            )
        };
        lcs_sim += cur;
    }
    if lcs_sim >= score_cutoff {
        lcs_sim
    } else {
        0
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

/// mbleven2018 table — same encoding as the C++ source.
fn lcs_mbleven2018_matrix(max_misses: usize, len_diff: usize) -> &'static [u8] {
    // The C++ table is a 2D array indexed by (max_misses, len_diff). Mirror
    // it with a flat slice per row, indexed by len_diff.
    static ROW_1: &[u8] = &[0x01];
    static ROW_2: &[u8] = &[0x09, 0x06];
    static ROW_3: &[u8] = &[0x25, 0x19, 0x16];
    static ROW_4: &[u8] = &[0x96, 0x66, 0x5A, 0x99, 0x69, 0xA5];
    static ROW_5: &[u8] = &[0x65, 0x56, 0x95, 0x59];
    static ROW_6: &[u8] = &[0x15];
    static ROW_7: &[u8] = &[0x55];
    // The C++ flat-index lookup: ops_index = (max_misses + max_misses^2)/2 + len_diff - 1
    if max_misses == 0 {
        return &[];
    }
    if max_misses == 1 {
        return match len_diff {
            0 => &[],
            1 => ROW_1,
            _ => &[],
        };
    }
    if max_misses == 2 {
        return match len_diff {
            0 => ROW_2,
            1 => ROW_1,
            2 => ROW_6,
            _ => &[],
        };
    }
    if max_misses == 3 {
        return match len_diff {
            0 => ROW_2,
            1 => ROW_3,
            2 => ROW_6,
            3 => ROW_6,
            _ => &[],
        };
    }
    if max_misses == 4 {
        return match len_diff {
            0 => ROW_4,
            1 => ROW_3,
            2 => ROW_5,
            3 => ROW_6,
            4 => ROW_7,
            _ => &[],
        };
    }
    &[]
}

fn lcs_mbleven2018<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    assert!(!s1.is_empty());
    assert!(!s2.is_empty());
    let (s1, s2) = if s1.len() < s2.len() {
        (s2, s1)
    } else {
        (s1, s2)
    };
    let len1 = s1.len();
    let len2 = s2.len();
    let len_diff = len1 - len2;
    let max_misses = len1 + len2 - 2 * score_cutoff;
    let possible_ops = lcs_mbleven2018_matrix(max_misses, len_diff);
    let mut max_len = 0usize;
    for &ops_encoded in possible_ops {
        if ops_encoded == 0 {
            break;
        }
        let mut ops = ops_encoded;
        let mut i = 0usize;
        let mut j = 0usize;
        let mut cur_len = 0usize;
        while i < s1.len() && j < s2.len() {
            if s1[i] != s2[j] {
                if ops == 0 {
                    break;
                }
                if ops & 1 != 0 {
                    i += 1;
                } else if ops & 2 != 0 {
                    j += 1;
                }
                ops >>= 2;
            } else {
                cur_len += 1;
                i += 1;
                j += 1;
            }
        }
        if cur_len > max_len {
            max_len = cur_len;
        }
    }
    if max_len >= score_cutoff {
        max_len
    } else {
        0
    }
}

/// Hyyrö LCS — the inner bit-parallel loop runs on a `Vec<u64>` of `S`
/// values, one per 64-char block of the pattern. We unroll the first
/// 1–8 blocks; longer strings fall through to the blockwise version below.
fn longest_common_subsequence<
    PMV,
    T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey,
>(
    pm: &PMV,
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize
where
    PMV: LcsBlockView<T>,
{
    let words = pm.size();
    assert!(score_cutoff <= s1.len());
    assert!(score_cutoff <= s2.len());

    let band_width_left = s1.len() - score_cutoff;
    let band_width_right = s2.len() - score_cutoff;
    let full_band = band_width_left + 1 + band_width_right;
    let word_size = 64usize;
    let full_band_words = std::cmp::min(words, full_band / word_size + 2);

    if full_band_words < words {
        return lcs_blockwise(pm, s1, s2, score_cutoff);
    }
    // We unroll by `words` for `words ∈ 1..=8`.
    match words {
        0 => 0,
        1 => lcs_unroll::<1, _, T>(pm, s1, s2, score_cutoff),
        2 => lcs_unroll::<2, _, T>(pm, s1, s2, score_cutoff),
        3 => lcs_unroll::<3, _, T>(pm, s1, s2, score_cutoff),
        4 => lcs_unroll::<4, _, T>(pm, s1, s2, score_cutoff),
        5 => lcs_unroll::<5, _, T>(pm, s1, s2, score_cutoff),
        6 => lcs_unroll::<6, _, T>(pm, s1, s2, score_cutoff),
        7 => lcs_unroll::<7, _, T>(pm, s1, s2, score_cutoff),
        8 => lcs_unroll::<8, _, T>(pm, s1, s2, score_cutoff),
        _ => lcs_blockwise(pm, s1, s2, score_cutoff),
    }
}

trait LcsBlockView<T: Copy> {
    fn size(&self) -> usize;
    fn get(&self, block: usize, ch: T) -> u64;
}

impl<T: Copy + crate::details::pattern_match_vector::ToKey> LcsBlockView<T>
    for Box<[PatternMatchVector]>
{
    fn size(&self) -> usize {
        self.len()
    }

    fn get(&self, block: usize, ch: T) -> u64 {
        self[block].get(0, ch)
    }
}

impl<T: Copy + crate::details::pattern_match_vector::ToKey> LcsBlockView<T> for PatternMatchVector {
    fn size(&self) -> usize {
        PatternMatchVector::size(self)
    }
    fn get(&self, block: usize, ch: T) -> u64 {
        PatternMatchVector::get(self, block, ch)
    }
}

impl<T: Copy + crate::details::pattern_match_vector::ToKey> LcsBlockView<T>
    for BlockPatternMatchVector
{
    fn size(&self) -> usize {
        BlockPatternMatchVector::size(self)
    }
    fn get(&self, block: usize, ch: T) -> u64 {
        BlockPatternMatchVector::get(self, block, ch)
    }
}

fn lcs_unroll<const N: usize, PMV, T: Copy + PartialEq>(
    pm: &PMV,
    _s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize
where
    PMV: LcsBlockView<T>,
{
    let mut s_words = [u64::MAX; N];
    let mut sim = 0usize;
    let mut carry: u64;
    for ch in s2.iter().copied() {
        carry = 0;
        for word in 0..N {
            let matches = pm.get(word, ch);
            let u = s_words[word] & matches;
            let x = addc64(s_words[word], u, carry, &mut carry);
            s_words[word] = x | (s_words[word] - u);
        }
    }
    for word in 0..N {
        sim += popcount(!s_words[word]);
    }
    if sim < score_cutoff {
        0
    } else {
        sim
    }
}

fn lcs_blockwise<PMV, T: Copy + PartialEq>(
    pm: &PMV,
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize
where
    PMV: LcsBlockView<T>,
{
    let words = pm.size();
    assert!(score_cutoff <= s1.len());
    assert!(score_cutoff <= s2.len());

    let mut s_words = vec![u64::MAX; words];
    let band_width_left = s1.len() - score_cutoff;
    let band_width_right = s2.len() - score_cutoff;
    let mut first_block = 0usize;
    let mut last_block = std::cmp::min(words, (band_width_left + 1 + 63) / 64);

    for (row, ch) in s2.iter().copied().enumerate() {
        let mut carry: u64 = 0;
        for word in first_block..last_block {
            let matches = pm.get(word, ch);
            let stemp = s_words[word];
            let u = stemp & matches;
            let x = addc64(stemp, u, carry, &mut carry);
            s_words[word] = x | (stemp - u);
        }
        if row > band_width_right {
            first_block = (row - band_width_right) / 64;
        }
        // The next row can reach column row + 1 + band_width_left, inclusive.
        // A column on a word boundary needs the next word already active.
        last_block = words.min((row + 2 + band_width_left).div_ceil(64));
    }

    let sim: usize = s_words.iter().map(|s| popcount(!s)).sum();
    if sim < score_cutoff {
        0
    } else {
        sim
    }
}

#[inline]
fn addc64(a: u64, b: u64, carry_in: u64, carry_out: &mut u64) -> u64 {
    let (s1, c1) = a.overflowing_add(b);
    let sum = s1.wrapping_add(carry_in);
    *carry_out = (c1 as u64) | (sum < s1) as u64;
    sum
}

/// Editops for LCSseq — recover the alignment from a recorded bit matrix.
/// This is a port of `recover_alignment` from the C++ source. We re-run the
/// algorithm with the matrix recorded so the recovery walk can follow the
/// bit states.
pub fn lcs_seq_editops<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey>(
    s1: &[T],
    s2: &[T],
) -> crate::edit_ops::Editops {
    let mut s1 = s1;
    let mut s2 = s2;
    let (prefix_len, suffix_len) = remove_common_affix(&mut s1, &mut s2);
    let matrix = lcs_matrix(s1, s2);
    let dist = s1.len() + s2.len() - 2 * matrix.sim;
    let mut editops = crate::edit_ops::Editops::with_capacity(dist);
    if dist == 0 {
        editops.set_src_len(s1.len() + prefix_len + suffix_len);
        editops.set_dest_len(s2.len() + prefix_len + suffix_len);
        return editops;
    }

    let mut col = s1.len();
    let mut row = s2.len();
    let mut dist_left = dist;
    let band_width_right = s2.len() - matrix.sim;

    // Walked back-to-front (from the end of both sequences to the start),
    // so the ops are produced in reverse alignment order. The C++ original
    // writes each op directly at its final index (`editops[dist]`, `dist`
    // counting down) instead of appending — collecting into a `Vec` and
    // reversing afterward (as `levenshtein_editops` already does) is the
    // equivalent Rust shape. A previous version appended these directly
    // into the returned `Editops` without reversing, which left the ops
    // in descending src/dest position order; `editops_apply_impl` walks
    // `ops.iter()` assuming ascending order, so applying them silently
    // scrambled the reconstructed string instead of erroring.
    let mut ops: Vec<crate::edit_ops::EditOp> = Vec::with_capacity(dist);

    while row > 0 && col > 0 {
        if matrix.s.test_bit(row - 1, col - 1, false) {
            // Deletion.
            dist_left -= 1;
            col -= 1;
            ops.push(crate::edit_ops::EditOp::new(
                crate::edit_ops::EditType::Delete,
                col + prefix_len,
                row + prefix_len,
            ));
        } else {
            row -= 1;
            if row > 0 && !matrix.s.test_bit(row - 1, col - 1, false) {
                // Insertion.
                dist_left -= 1;
                ops.push(crate::edit_ops::EditOp::new(
                    crate::edit_ops::EditType::Insert,
                    col + prefix_len,
                    row + prefix_len,
                ));
            } else {
                col -= 1;
                debug_assert!(s1[col] == s2[row]);
            }
        }
    }
    while col > 0 {
        dist_left -= 1;
        col -= 1;
        ops.push(crate::edit_ops::EditOp::new(
            crate::edit_ops::EditType::Delete,
            col + prefix_len,
            row + prefix_len,
        ));
    }
    while row > 0 {
        dist_left -= 1;
        row -= 1;
        ops.push(crate::edit_ops::EditOp::new(
            crate::edit_ops::EditType::Insert,
            col + prefix_len,
            row + prefix_len,
        ));
    }
    debug_assert!(dist_left == 0);
    debug_assert!(band_width_right + prefix_len <= s2.len() + suffix_len); // sanity check
    ops.reverse();
    for op in ops {
        editops.push(op);
    }
    editops.set_src_len(s1.len() + prefix_len + suffix_len);
    editops.set_dest_len(s2.len() + prefix_len + suffix_len);
    editops
}

struct LcsMatrixResult {
    sim: usize,
    s: crate::details::metrics::ShiftedBitMatrix<u64>,
}

fn lcs_matrix<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey>(
    s1: &[T],
    s2: &[T],
) -> LcsMatrixResult {
    if s1.is_empty() {
        return LcsMatrixResult {
            sim: 0,
            s: crate::details::metrics::ShiftedBitMatrix::new(0, 0, u64::MAX),
        };
    }
    let n = (s1.len() + 63) / 64;
    let words = std::cmp::max(n, 1);
    let mut matrix = crate::details::metrics::ShiftedBitMatrix::new(s2.len(), words, u64::MAX);
    let mut s_words = vec![u64::MAX; words];
    let mut carry: u64;
    for (row, ch) in s2.iter().copied().enumerate() {
        carry = 0;
        for word in 0..words {
            let matches: u64 = if n == 1 {
                let pm = PatternMatchVector::from_slice(s1);
                pm.get(0, ch)
            } else {
                let pm = BlockPatternMatchVector::from_slice(s1);
                pm.get(word, ch)
            };
            let u = s_words[word] & matches;
            let x = addc64(s_words[word], u, carry, &mut carry);
            s_words[word] = x | (s_words[word] - u);
            matrix.row_mut(row)[word] = s_words[word];
        }
    }
    let sim: usize = s_words.iter().map(|s| popcount(!s)).sum();
    LcsMatrixResult { sim, s: matrix }
}

/// `Indel` distance (insertion / deletion only) — `(len1 + len2) - 2 * lcs`.
///
/// The C++ `Indel` metric is a thin wrapper over `LCSseq`; we port it the same
/// way.
pub fn indel_distance<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey>(
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize {
    let maximum = s1.len() + s2.len();
    if maximum == 0 {
        return 0;
    }
    let lcs_cutoff = maximum / 2;
    let lcs_cutoff = lcs_cutoff.saturating_sub(score_cutoff);
    let lcs_sim = lcs_seq_similarity(s1, s2, lcs_cutoff);
    let dist = maximum - 2 * lcs_sim;
    if dist <= score_cutoff {
        dist
    } else {
        score_cutoff + 1
    }
}

pub fn indel_similarity<T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey>(
    s1: &[T],
    s2: &[T],
    score_cutoff: usize,
) -> usize {
    let maximum = s1.len() + s2.len();
    let dist = indel_distance(s1, s2, maximum - score_cutoff);
    let sim = maximum - dist;
    if sim >= score_cutoff {
        sim
    } else {
        0
    }
}

pub fn indel_normalized_similarity<
    T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: f64,
) -> f64 {
    let maximum = s1.len() + s2.len();
    if maximum == 0 {
        return if s1.is_empty() && s2.is_empty() {
            1.0
        } else {
            0.0
        };
    }
    let cutoff_distance =
        (f64::ceil((maximum as f64) * (1.0 - score_cutoff)) as usize).min(maximum);
    let dist = indel_distance(s1, s2, cutoff_distance);
    let norm_dist = (dist as f64) / (maximum as f64);
    let norm_sim = 1.0 - norm_dist;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

pub fn indel_normalized_distance<
    T: Copy + PartialEq + crate::details::pattern_match_vector::ToKey,
>(
    s1: &[T],
    s2: &[T],
    score_cutoff: f64,
) -> f64 {
    let maximum = s1.len() + s2.len();
    if maximum == 0 {
        return 0.0;
    }
    let cutoff_distance = (f64::ceil((maximum as f64) * score_cutoff) as usize).min(maximum);
    let dist = indel_distance(s1, s2, cutoff_distance);
    let norm_dist = (dist as f64) / (maximum as f64);
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

// Re-export the C++-style `LevenshteinWeightTable` for callers that want to
// use the LCSseq scorer through the weighted Levenshtein path.
pub use crate::common::LevenshteinWeightTable as LCSseqWeightTable;
#[allow(dead_code)]
const _: Option<LevenshteinWeightTable> = None;
