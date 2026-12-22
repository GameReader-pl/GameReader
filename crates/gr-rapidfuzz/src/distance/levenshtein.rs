//! `Levenshtein` distance (uniform-weight Wagner-Fischer DP plus the
//! Hirschberg-style edit-ops recovery). The C++ source has a long path
//! ladder (mbleven2018, Hyyrö < 64, Myers blockwise, Hirschberg for
//! editops); this initial port ships the uniform-weight Wagner-Fischer
//! algorithm with a correct edit-ops backtrack. The performance plan in
//! `AGENTS.md` describes the bit-parallel paths that follow this port.
//!
//! The weighted Levenshtein (general insert/delete/replace costs) is
//! supported via `LevenshteinWeightTable` — same Wagner-Fischer DP, different
//! recurrence.

use crate::common::LevenshteinWeightTable;
use crate::details::remove_common_affix;
use crate::edit_ops::{EditOp, EditType, Editops};

/// Uniform-weight Levenshtein distance.
pub fn levenshtein_distance<T: PartialEq>(
    s1: &[T],
    s2: &[T],
    weights: LevenshteinWeightTable,
    score_cutoff: usize,
) -> usize {
    let len1 = s1.len();
    let len2 = s2.len();
    let min_dist = min_lev_distance(len1, len2, weights);
    if min_dist > score_cutoff {
        return score_cutoff + 1;
    }
    if len1 == 0 {
        // Every char of s2 must be inserted — this costs `insert_cost` per
        // char, not `1` per char, for a weighted table. (A prior version
        // returned `len2` unconditionally here, which only happened to be
        // correct for the uniform (1,1,1) table.)
        let total = len2 * weights.insert_cost;
        return if total <= score_cutoff {
            total
        } else {
            score_cutoff + 1
        };
    }
    if len2 == 0 {
        let total = len1 * weights.delete_cost;
        return if total <= score_cutoff {
            total
        } else {
            score_cutoff + 1
        };
    }
    // For weighted cases fall through to the general DP. For uniform
    // (1, 1, 1) use the simpler DP below.
    if weights == LevenshteinWeightTable::new(1, 1, 1) {
        let mut s1 = s1;
        let mut s2 = s2;
        let (prefix, _suffix) = remove_common_affix(&mut s1, &mut s2);
        let _ = prefix;
        if s1.is_empty() {
            let total = s2.len();
            return if total <= score_cutoff {
                total
            } else {
                score_cutoff + 1
            };
        }
        let dist = levenshtein_uniform_wagner_fischer(s1, s2);
        if dist <= score_cutoff {
            dist
        } else {
            score_cutoff + 1
        }
    } else {
        let mut s1 = s1;
        let mut s2 = s2;
        let (prefix, _suffix) = remove_common_affix(&mut s1, &mut s2);
        let _ = prefix;
        let dist = levenshtein_weighted_wagner_fischer(s1, s2, weights);
        if dist <= score_cutoff {
            dist
        } else {
            score_cutoff + 1
        }
    }
}

#[inline]
fn min_lev_distance(len1: usize, len2: usize, weights: LevenshteinWeightTable) -> usize {
    if len1 > len2 {
        (len1 - len2) * weights.delete_cost
    } else {
        (len2 - len1) * weights.insert_cost
    }
}

fn levenshtein_uniform_wagner_fischer<T: PartialEq>(s1: &[T], s2: &[T]) -> usize {
    let n = s1.len();
    let m = s2.len();
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];
    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = if s1[i - 1] == s2[j - 1] { 0 } else { 1 };
            let del = prev[j] + 1;
            let ins = curr[j - 1] + 1;
            let sub = prev[j - 1] + cost;
            curr[j] = del.min(ins).min(sub);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[m]
}

fn levenshtein_weighted_wagner_fischer<T: PartialEq>(
    s1: &[T],
    s2: &[T],
    w: LevenshteinWeightTable,
) -> usize {
    let n = s1.len();
    let m = s2.len();
    let mut prev: Vec<usize> = vec![0; m + 1];
    for j in 0..=m {
        prev[j] = j * w.insert_cost;
    }
    let mut curr = vec![0usize; m + 1];
    for i in 1..=n {
        curr[0] = i * w.delete_cost;
        let mut prev_diag = prev[0];
        prev[0] = curr[0];
        for j in 1..=m {
            let saved_prev_diag = prev[j];
            let cost = if s1[i - 1] == s2[j - 1] {
                0
            } else {
                w.replace_cost
            };
            let del = prev[j] + w.delete_cost;
            let ins = curr[j - 1] + w.insert_cost;
            let sub = prev_diag + cost;
            let v = del.min(ins).min(sub);
            curr[j] = v;
            prev_diag = saved_prev_diag;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[m]
}

/// Levenshtein similarity — `max(len1, len2) - distance` for uniform weights.
pub fn levenshtein_similarity<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: usize) -> usize {
    let maximum = s1.len().max(s2.len());
    let dist = levenshtein_distance(
        s1,
        s2,
        LevenshteinWeightTable::new(1, 1, 1),
        maximum - score_cutoff,
    );
    let sim = maximum - dist;
    if sim >= score_cutoff {
        sim
    } else {
        0
    }
}

pub fn levenshtein_normalized_similarity<T: PartialEq>(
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
    let sim = levenshtein_similarity(s1, s2, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

pub fn levenshtein_normalized_distance<T: PartialEq>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return 0.0;
    }
    let dist = levenshtein_distance(s1, s2, LevenshteinWeightTable::new(1, 1, 1), usize::MAX);
    let norm_dist = dist as f64 / maximum;
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

/// Levenshtein edit-ops — recover the alignment by recording the DP matrix
/// and walking it back from `(n, m)` to `(0, 0)`.
pub fn levenshtein_editops<T: PartialEq>(s1: &[T], s2: &[T]) -> Editops {
    let n = s1.len();
    let m = s2.len();
    let mut matrix: Vec<usize> = vec![0; (n + 1) * (m + 1)];
    let idx = |i: usize, j: usize| i * (m + 1) + j;
    for i in 0..=n {
        matrix[idx(i, 0)] = i;
    }
    for j in 0..=m {
        matrix[idx(0, j)] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = if s1[i - 1] == s2[j - 1] { 0 } else { 1 };
            let del = matrix[idx(i - 1, j)] + 1;
            let ins = matrix[idx(i, j - 1)] + 1;
            let sub = matrix[idx(i - 1, j - 1)] + cost;
            matrix[idx(i, j)] = del.min(ins).min(sub);
        }
    }

    let mut ops: Vec<EditOp> = Vec::new();
    let mut i = n;
    let mut j = m;
    while i > 0 || j > 0 {
        if i > 0
            && j > 0
            && s1[i - 1] == s2[j - 1]
            && matrix[idx(i, j)] == matrix[idx(i - 1, j - 1)]
        {
            // Match.
            i -= 1;
            j -= 1;
            continue;
        }
        if i > 0 && j > 0 && matrix[idx(i, j)] == matrix[idx(i - 1, j - 1)] + 1 {
            // Replace.
            ops.push(EditOp::new(EditType::Replace, i - 1, j - 1));
            i -= 1;
            j -= 1;
            continue;
        }
        if j > 0 && matrix[idx(i, j)] == matrix[idx(i, j - 1)] + 1 {
            // Insert.
            ops.push(EditOp::new(EditType::Insert, i, j - 1));
            j -= 1;
            continue;
        }
        if i > 0 && matrix[idx(i, j)] == matrix[idx(i - 1, j)] + 1 {
            // Delete.
            ops.push(EditOp::new(EditType::Delete, i - 1, j));
            i -= 1;
            continue;
        }
        // Safety net (shouldn't happen for a correct DP).
        break;
    }
    ops.reverse();

    let mut editops = Editops::with_capacity(ops.len());
    for op in ops {
        editops.push(op);
    }
    editops.set_src_len(n);
    editops.set_dest_len(m);
    editops
}

/// Cached Levenshtein scorer.
#[derive(Clone)]
pub struct CachedLevenshtein<T: PartialEq> {
    s1: Vec<T>,
}

impl<T: Copy + PartialEq> CachedLevenshtein<T> {
    pub fn new(s1: &[T]) -> Self {
        Self { s1: s1.to_vec() }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        levenshtein_distance(
            &self.s1,
            s2,
            LevenshteinWeightTable::new(1, 1, 1),
            score_cutoff,
        )
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        levenshtein_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_distance(&self, s2: &[T], score_cutoff: f64) -> f64 {
        levenshtein_normalized_distance(&self.s1, s2, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        levenshtein_normalized_similarity(&self.s1, s2, score_cutoff)
    }

    pub fn editops(&self, s2: &[T]) -> Editops {
        levenshtein_editops(&self.s1, s2)
    }

    pub fn source(&self) -> &[T] {
        &self.s1
    }
}
