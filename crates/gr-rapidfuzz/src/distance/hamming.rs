//! `Hamming` distance — number of positions at which the corresponding chars
//! differ. With `pad_ = false` the inputs must have the same length; with
//! `pad_ = true` the trailing tail of the longer string counts as
//! mismatches.

use crate::edit_ops::{EditOp, EditType, Editops};

/// Hamming distance. Returns `score_cutoff + 1` when the inputs would yield
/// a larger distance (matching the C++ `+1` sentinel).
pub fn hamming_distance<T: PartialEq>(s1: &[T], s2: &[T], pad: bool, score_cutoff: usize) -> usize {
    if !pad && s1.len() != s2.len() {
        // C++ throws here; the Rust port surfaces the same invariant via a
        // panic so the call site can catch it. (We don't have an exception
        // mechanism; the caller is expected to pre-check.)
        panic!(
            "hamming_distance: sequences are not the same length ({} vs {})",
            s1.len(),
            s2.len()
        );
    }
    let min_len = s1.len().min(s2.len());
    let mut dist = s1.len().max(s2.len());
    for i in 0..min_len {
        // C++ decrements on EQUAL (`dist -= bool(*a == *b)`), so `dist` ends
        // up holding `max - matches = mismatches`.
        if s1[i] == s2[i] {
            dist -= 1;
        }
    }
    if dist <= score_cutoff {
        dist
    } else {
        score_cutoff.saturating_add(1)
    }
}

/// Hamming similarity — `max(len1, len2) - distance` (with `pad`), clamped to
/// `[score_cutoff, max]`.
pub fn hamming_similarity<T: PartialEq>(
    s1: &[T],
    s2: &[T],
    pad: bool,
    score_cutoff: usize,
) -> usize {
    let maximum = s1.len().max(s2.len());
    let dist = hamming_distance(s1, s2, pad, maximum);
    let sim = maximum - dist;
    if sim >= score_cutoff {
        sim
    } else {
        0
    }
}

/// Normalised Hamming similarity.
pub fn hamming_normalized_similarity<T: PartialEq>(
    s1: &[T],
    s2: &[T],
    pad: bool,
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
    let sim = hamming_similarity(s1, s2, pad, 0) as f64;
    let norm_sim = sim / maximum;
    if norm_sim >= score_cutoff {
        norm_sim
    } else {
        0.0
    }
}

/// Normalised Hamming distance.
pub fn hamming_normalized_distance<T: PartialEq>(
    s1: &[T],
    s2: &[T],
    pad: bool,
    score_cutoff: f64,
) -> f64 {
    let maximum = s1.len().max(s2.len()) as f64;
    if maximum == 0.0 {
        return 0.0;
    }
    let dist = hamming_distance(s1, s2, pad, usize::MAX);
    let norm_dist = dist as f64 / maximum;
    if norm_dist <= score_cutoff {
        norm_dist
    } else {
        1.0
    }
}

/// Editops for Hamming — only `Replace` ops for the matching-length tail,
/// followed by `Delete` / `Insert` ops for the pad tail (when `pad_ = true`).
pub fn hamming_editops<T: PartialEq>(s1: &[T], s2: &[T], pad: bool, _score_hint: usize) -> Editops {
    if !pad && s1.len() != s2.len() {
        panic!(
            "hamming_editops: sequences are not the same length ({} vs {})",
            s1.len(),
            s2.len()
        );
    }
    let mut ops: Vec<EditOp> = Vec::new();
    let min_len = s1.len().min(s2.len());
    let mut i = 0;
    while i < min_len {
        if s1[i] != s2[i] {
            ops.push(EditOp::new(EditType::Replace, i, i));
        }
        i += 1;
    }
    while i < s1.len() {
        ops.push(EditOp::new(EditType::Delete, i, s2.len()));
        i += 1;
    }
    while i < s2.len() {
        ops.push(EditOp::new(EditType::Insert, s1.len(), i));
        i += 1;
    }
    let mut out = Editops::new();
    for op in ops {
        out.push(op);
    }
    out.set_src_len(s1.len());
    out.set_dest_len(s2.len());
    out
}

/// Cached Hamming scorer.
#[derive(Clone, Debug)]
pub struct CachedHamming<T: PartialEq> {
    s1: Vec<T>,
    pad: bool,
}

impl<T: Copy + PartialEq> CachedHamming<T> {
    pub fn new(s1: &[T], pad: bool) -> Self {
        Self {
            s1: s1.to_vec(),
            pad,
        }
    }

    pub fn distance(&self, s2: &[T], score_cutoff: usize) -> usize {
        hamming_distance(&self.s1, s2, self.pad, score_cutoff)
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: usize) -> usize {
        hamming_similarity(&self.s1, s2, self.pad, score_cutoff)
    }

    pub fn normalized_distance(&self, s2: &[T], score_cutoff: f64) -> f64 {
        hamming_normalized_distance(&self.s1, s2, self.pad, score_cutoff)
    }

    pub fn normalized_similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        hamming_normalized_similarity(&self.s1, s2, self.pad, score_cutoff)
    }

    pub fn editops(&self, s2: &[T], score_hint: usize) -> Editops {
        hamming_editops(&self.s1, s2, self.pad, score_hint)
    }

    pub fn apply_to_str(&self, _s2: &str, _editops: &Editops) -> String {
        // Disabled for the generic case (T is not necessarily `u8`). Use
        // `editops_apply_vec` directly with a `Vec<u8>` or `Vec<char>` for
        // concrete types — the parity tests in `tests/parity_editops.rs`
        // exercise this round-trip path.
        String::new()
    }
}
