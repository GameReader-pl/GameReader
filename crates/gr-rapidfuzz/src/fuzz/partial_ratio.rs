//! `fuzz::partial_ratio` — best Indel ratio over every window of the longer
//! string against the shorter one. Mirrors the C++ `partial_ratio_impl`:
//! - When `s1.len() <= s2.len()`, scan every `s2[i..i+len1]` window.
//! - Use the cached `CharSet` of `s1`'s characters to skip windows that
//!   cannot match (the last / first char of the window must be present in
//!   `s1`).
//! - When `s2.len() > s1.len()`, the binary-search sub-window loop kicks in
//!   (each candidate window's score is cached; the search refines the window
//!   that holds the best score so far).

use crate::common::{abs_diff, norm_distance};
use crate::details::char_set::CharSet;
use crate::details::pattern_match_vector::ToKey;
use crate::fuzz::ratio::CachedRatio;

#[derive(Clone, Debug)]
pub struct ScoreAlignment {
    pub score: f64,
    pub src_start: usize,
    pub src_end: usize,
    pub dest_start: usize,
    pub dest_end: usize,
}

/// Partial-ratio scoring with alignment info.
pub fn partial_ratio_alignment<T: Copy + PartialEq + ToKey + std::cmp::Ord>(
    s1: &[T],
    s2: &[T],
    score_cutoff: f64,
) -> ScoreAlignment {
    if s1.is_empty() && s2.is_empty() {
        return ScoreAlignment {
            score: 100.0,
            src_start: 0,
            src_end: 0,
            dest_start: 0,
            dest_end: 0,
        };
    }
    if s1.is_empty() || s2.is_empty() {
        return ScoreAlignment {
            score: 0.0,
            src_start: 0,
            src_end: 0,
            dest_start: 0,
            dest_end: 0,
        };
    }
    // The C++ version swaps so `s1` is the shorter one.
    if s1.len() > s2.len() {
        let mut res = partial_ratio_alignment(s2, s1, score_cutoff);
        std::mem::swap(&mut res.src_start, &mut res.dest_start);
        std::mem::swap(&mut res.src_end, &mut res.dest_end);
        return res;
    }
    let cached_ratio = CachedRatio::new(s1);
    let mut char_set: CharSet<T> = CharSet::new();
    for ch in s1 {
        char_set.insert(*ch);
    }
    partial_ratio_impl(s1, s2, &cached_ratio, &char_set, score_cutoff)
}

/// Best alignment of `s1` against a window of `s2` **of the same length** —
/// i.e. "where in `s2` does the whole of `s1` sit?". Requires `s2.len() >=
/// s1.len()`; `score` is `0.0` when nothing reaches `score_cutoff`.
///
/// Rather than score every one of the `len2 - len1 + 1` window positions, this
/// walks them divide-and-conquer style (the C++ `partial_ratio` search):
/// each step scores a window's two ends and only recurses into it when the
/// edit budget left between them could still beat the best distance so far.
fn best_full_window<T: Copy + PartialEq + ToKey>(
    s1: &[T],
    s2: &[T],
    cached_ratio: &CachedRatio<T>,
    score_cutoff: f64,
) -> ScoreAlignment {
    let len1 = s1.len();
    let len2 = s2.len();
    let mut res = ScoreAlignment {
        score: 0.0,
        src_start: 0,
        src_end: len1,
        dest_start: 0,
        dest_end: len1,
    };
    debug_assert!(len2 >= len1);
    let maximum = len1 * 2;
    let norm_cutoff = crate::common::norm_sim_to_norm_dist(score_cutoff / 100.0);
    let mut cutoff_dist = f64::ceil((maximum as f64) * norm_cutoff) as usize;
    let mut best_dist = usize::MAX;
    let positions = len2 - len1 + 1;
    let mut scores = vec![usize::MAX; positions];
    let mut windows: Vec<(usize, usize)> = vec![(0, positions - 1)];
    let mut new_windows: Vec<(usize, usize)> = Vec::new();
    while !windows.is_empty() {
        for w in windows.iter() {
            for &pos in &[w.0, w.1] {
                if scores[pos] == usize::MAX {
                    let subseq = &s2[pos..pos + len1];
                    let d = cached_ratio.cached_indel.distance(subseq, usize::MAX);
                    scores[pos] = d;
                    if d < cutoff_dist {
                        cutoff_dist = d;
                        best_dist = d;
                        res.dest_start = pos;
                        res.dest_end = pos + len1;
                        if best_dist == 0 {
                            res.score = 100.0;
                            return res;
                        }
                    }
                }
            }
            if w.1 - w.0 <= 1 {
                continue;
            }
            let known_edits = abs_diff(scores[w.0], scores[w.1]);
            let cell_diff = w.1 - w.0;
            let max_improvement = ((cell_diff - known_edits / 2) / 2) * 2;
            let min_score = scores[w.0].min(scores[w.1]).saturating_sub(max_improvement);
            if min_score < cutoff_dist {
                let center = cell_diff / 2;
                new_windows.push((w.0, w.0 + center));
                new_windows.push((w.0 + center, w.1));
            }
        }
        std::mem::swap(&mut windows, &mut new_windows);
        new_windows.clear();
    }
    if best_dist != usize::MAX {
        let score = (1.0 - (best_dist as f64) / (maximum as f64)) * 100.0;
        res.score = if score < score_cutoff { 0.0 } else { score };
    }
    res
}

fn partial_ratio_impl<T: Copy + PartialEq + ToKey + std::cmp::Ord>(
    s1: &[T],
    s2: &[T],
    cached_ratio: &CachedRatio<T>,
    char_set: &CharSet<T>,
    score_cutoff: f64,
) -> ScoreAlignment {
    let len1 = s1.len();
    let len2 = s2.len();
    let mut res = if len2 > len1 {
        best_full_window(s1, s2, cached_ratio, score_cutoff)
    } else {
        ScoreAlignment {
            score: 0.0,
            src_start: 0,
            src_end: len1,
            dest_start: 0,
            dest_end: len1,
        }
    };
    if res.score == 100.0 {
        return res;
    }
    // Tail-window scan (last `i` chars of s2 vs s1).
    for i in 1..len1 {
        let subseq = &s2[..i];
        if !char_set.find(subseq[subseq.len() - 1]) {
            continue;
        }
        let r = cached_ratio.similarity(subseq);
        if r > res.score {
            res.score = r;
            res.dest_start = 0;
            res.dest_end = i;
            if res.score == 100.0 {
                return res;
            }
        }
    }
    for i in (len2 - len1)..len2 {
        let subseq = &s2[i..];
        if !char_set.find(subseq[0]) {
            continue;
        }
        let r = cached_ratio.similarity(subseq);
        if r > res.score {
            res.score = r;
            res.dest_start = i;
            res.dest_end = len2;
            if res.score == 100.0 {
                return res;
            }
        }
    }
    if res.score > 100.0 {
        res.score = 100.0;
    }
    if res.score < score_cutoff {
        res.score = 0.0;
    }
    res
}

/// Plain partial-ratio score (no alignment info).
pub fn partial_ratio<T: Copy + PartialEq + ToKey + std::cmp::Ord>(s1: &[T], s2: &[T]) -> f64 {
    partial_ratio_alignment(s1, s2, 0.0).score
}

/// Cached partial-ratio. Preprocessing `s1` — its Indel block pattern, its
/// `CharSet`, and its membership sketch — happens once here instead of on every
/// call, which is what makes scanning one needle against many candidates
/// affordable.
#[derive(Clone)]
pub struct CachedPartialRatio<T: Copy + PartialEq + ToKey + std::cmp::Ord> {
    pub(crate) cached_ratio: CachedRatio<T>,
    pub(crate) char_set: CharSet<T>,
    s1: Vec<T>,
    /// 256-bit membership sketch of `s1`'s characters, indexed by the low byte
    /// of each character's key. Collisions only ever add false positives, so a
    /// character the sketch rejects is definitely absent from `s1`.
    sketch: [u64; 4],
    /// 1024-bit membership sketch of `s1`'s adjacent character *pairs*. Far
    /// more selective than the single-character sketch: unrelated prose shares
    /// most of an alphabet but very few bigrams.
    bigrams: [u64; 16],
}

/// Bit index of the pair `(a, b)` in the 1024-bit bigram sketch.
#[inline]
fn bigram_bit(a: u64, b: u64) -> usize {
    let mixed = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((mixed >> 52) & 0x3FF) as usize
}

#[inline]
fn sketch_has(sketch: &[u64], bit: usize) -> bool {
    sketch[bit >> 6] >> (bit & 63) & 1 == 1
}

impl<T: Copy + PartialEq + ToKey + std::cmp::Ord> CachedPartialRatio<T> {
    pub fn new(s1: &[T]) -> Self {
        let mut char_set: CharSet<T> = CharSet::new();
        let mut sketch = [0u64; 4];
        let mut bigrams = [0u64; 16];
        for ch in s1 {
            char_set.insert(*ch);
            let key = (ch.to_key() & 0xFF) as usize;
            sketch[key >> 6] |= 1u64 << (key & 63);
        }
        for pair in s1.windows(2) {
            let bit = bigram_bit(pair[0].to_key(), pair[1].to_key());
            bigrams[bit >> 6] |= 1u64 << (bit & 63);
        }
        Self {
            cached_ratio: CachedRatio::new(s1),
            char_set,
            s1: s1.to_vec(),
            sketch,
            bigrams,
        }
    }

    pub fn similarity(&self, s2: &[T]) -> f64 {
        if self.s1.len() > s2.len() {
            return partial_ratio(&self.s1, s2);
        }
        let r = partial_ratio_impl(&self.s1, s2, &self.cached_ratio, &self.char_set, 0.0);
        r.score
    }

    /// [`partial_ratio_alignment`] against `s2`, reusing this instance's
    /// preprocessed `s1`. Identical results, without rebuilding the cache per
    /// candidate.
    pub fn alignment(&self, s2: &[T], score_cutoff: f64) -> ScoreAlignment {
        if self.s1.len() > s2.len() {
            return partial_ratio_alignment(&self.s1, s2, score_cutoff);
        }
        partial_ratio_impl(
            &self.s1,
            s2,
            &self.cached_ratio,
            &self.char_set,
            score_cutoff,
        )
    }

    /// Best alignment of the **whole** of `s1` inside `s2` — "is `s1` contained
    /// here, and how well?" — or `None` when nothing reaches `score_cutoff`.
    ///
    /// Differs from [`Self::alignment`] in both cost and meaning by considering
    /// only windows of `s2` as long as `s1`. `partial_ratio` additionally scores
    /// every leading and trailing *partial* overlap, which is `2·|s1|` extra
    /// alignments per candidate — the dominant cost when scanning a corpus — and
    /// lets a fragment of `s1` overlapping an end of `s2` score high, which is
    /// the opposite of what containment means.
    ///
    /// Applies [`Self::may_contain`] first, so unrelated candidates cost one
    /// linear pass instead of an alignment.
    pub fn containment(&self, s2: &[T], score_cutoff: f64) -> Option<ScoreAlignment> {
        if !self.may_contain(s2, score_cutoff) {
            return None;
        }
        let res = best_full_window(&self.s1, s2, &self.cached_ratio, score_cutoff);
        (res.score > 0.0).then_some(res)
    }

    /// Cheap upper-bound test: `false` means **no** window of `s2` the length of
    /// `s1` can reach `score_cutoff`, so the alignment can be skipped entirely.
    ///
    /// Two sound bounds are rolled across `s2` at once, and a window must clear
    /// both. For equal-length strings the normalized Indel similarity is exactly
    /// `LCS / n`, so requiring `sim >= c` means `LCS >= c·n` and caps the indel
    /// distance at `d = 2n(1 - c)`. Then:
    ///
    /// * an LCS cannot be longer than the number of window characters that
    ///   occur in `s1` at all, so at least `c·n` of them must;
    /// * `d` edit operations destroy at most `2d` of a window's `n - 1`
    ///   bigrams, so at least `(n - 1) - 2d` of them must also be `s1` bigrams.
    ///
    /// The second bound is what does the work: unrelated prose shares nearly a
    /// whole alphabet but hardly any bigrams. Both sketches can only *over*-count
    /// (hash collisions, and repeated window q-grams matching one in `s1`),
    /// which makes this answer `true` too often — it never rejects a window that
    /// would have scored.
    pub fn may_contain(&self, s2: &[T], score_cutoff: f64) -> bool {
        let n = self.s1.len();
        if n == 0 || s2.len() < n {
            return false;
        }
        let chars_needed = (score_cutoff / 100.0 * n as f64).ceil() as usize;
        let max_indels = 2.0 * n as f64 * (1.0 - score_cutoff / 100.0);
        let bigrams_needed = (n as f64 - 1.0 - 2.0 * max_indels).ceil().max(0.0) as usize;
        if chars_needed == 0 && bigrams_needed == 0 {
            return true;
        }

        let has_char = |c: T| {
            let key = (c.to_key() & 0xFF) as usize;
            sketch_has(&self.sketch, key)
        };
        let has_bigram = |a: T, b: T| sketch_has(&self.bigrams, bigram_bit(a.to_key(), b.to_key()));

        // Window `[i - n, i)` of `s2`, rolled forward one character at a time.
        // A window holds `n` characters and the `n - 1` bigrams between them.
        let mut chars = s2[..n].iter().filter(|&&c| has_char(c)).count();
        let mut bigrams = s2[..n]
            .windows(2)
            .filter(|p| has_bigram(p[0], p[1]))
            .count();
        if chars >= chars_needed && bigrams >= bigrams_needed {
            return true;
        }
        for i in n..s2.len() {
            if has_char(s2[i]) {
                chars += 1;
            }
            if has_char(s2[i - n]) {
                chars -= 1;
            }
            if has_bigram(s2[i - 1], s2[i]) {
                bigrams += 1;
            }
            if has_bigram(s2[i - n], s2[i - n + 1]) {
                bigrams -= 1;
            }
            if chars >= chars_needed && bigrams >= bigrams_needed {
                return true;
            }
        }
        false
    }
}

// Re-export `norm_distance` so the `partial_ratio` module can use it (kept
// as a helper; silence unused warning when not consumed).
#[allow(dead_code)]
fn _norm_distance_used(dist: usize, lensum: usize) -> f64 {
    norm_distance(dist, lensum, 0.0)
}
