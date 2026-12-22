//! `Jaro` similarity — `0.0..=1.0`. Mirrors the C++ `Jaro_impl.hpp` counting
//! approach (no dynamic allocation beyond the two marker vectors sized once
//! to `min(len1, len2)`).

use crate::common::{blsi, blsr, countr_zero, popcount};
use crate::details::pattern_match_vector::{BlockPatternMatchVector, PatternMatchVector, ToKey};
use crate::details::remove_common_prefix;

/// Cached Jaro scorer.
#[derive(Clone)]
pub struct CachedJaro<T: Copy> {
    s1: Vec<T>,
    is_block: bool,
    pm: Option<PatternMatchVector>,
    block: Option<BlockPatternMatchVector>,
}

impl<T: Copy + PartialEq + ToKey> CachedJaro<T> {
    pub fn new(s1: &[T]) -> Self {
        let mut out = Self {
            s1: s1.to_vec(),
            is_block: false,
            pm: None,
            block: None,
        };
        if s1.len() <= 64 {
            out.pm = Some(PatternMatchVector::from_slice(s1));
        } else {
            out.block = Some(BlockPatternMatchVector::from_slice(s1));
            out.is_block = true;
        }
        out
    }

    pub fn source(&self) -> &[T] {
        &self.s1
    }

    pub fn similarity(&self, s2: &[T], score_cutoff: f64) -> f64 {
        jaro_similarity(&self.s1, s2, score_cutoff)
    }
}

#[inline]
fn jaro_length_filter_ok(p_len: usize, t_len: usize, score_cutoff: f64) -> bool {
    if p_len == 0 || t_len == 0 {
        return false;
    }
    let min_len = p_len.min(t_len) as f64;
    let sim = min_len / (p_len as f64) + min_len / (t_len as f64) + 1.0;
    (sim / 3.0) >= score_cutoff
}

#[inline]
fn jaro_common_char_filter_ok(
    p_len: usize,
    t_len: usize,
    common_chars: usize,
    score_cutoff: f64,
) -> bool {
    if common_chars == 0 {
        return false;
    }
    let sim = (common_chars as f64) / (p_len as f64) + (common_chars as f64) / (t_len as f64) + 1.0;
    (sim / 3.0) >= score_cutoff
}

#[inline]
fn jaro_bounds(p: &mut &[u32], t: &mut &[u32]) -> usize {
    let p_len = p.len();
    let t_len = t.len();
    let bound = if t_len > p_len { t_len / 2 } else { p_len / 2 };
    let bound = if bound > 0 { bound - 1 } else { 0 };
    if t_len > p_len {
        if t_len > p_len + bound {
            *t = &t[..p_len + bound];
        }
    } else if p_len > t_len + bound {
        *p = &p[..t_len + bound];
    }
    bound
}

/// Public Jaro similarity. Generic over `T` (must be `Copy + PartialEq +
/// ToKey`); pass `&str.chars().collect::<Vec<_>>()` for UTF-8 input or a
/// `&[u8]` for ASCII.
pub fn jaro_similarity<T: Copy + PartialEq + ToKey>(s1: &[T], s2: &[T], score_cutoff: f64) -> f64 {
    if score_cutoff > 1.0 {
        return 0.0;
    }
    if s1.is_empty() && s2.is_empty() {
        return 1.0;
    }
    if !jaro_length_filter_ok(s1.len(), s2.len(), score_cutoff) {
        return 0.0;
    }
    if s1.len() == 1 && s2.len() == 1 {
        return if s1[0] == s2[0] { 1.0 } else { 0.0 };
    }

    // Truncate s1/s2 to the Jaro-relevant window.
    let mut p: Vec<u32> = s1.iter().map(|c| c.to_key() as u32).collect();
    let mut t: Vec<u32> = s2.iter().map(|c| c.to_key() as u32).collect();
    let p_len = p.len();
    let t_len = t.len();
    let mut p_slice = p.as_slice();
    let mut t_slice = t.as_slice();
    let bound = jaro_bounds(&mut p_slice, &mut t_slice);
    let _ = (p_len, t_len);
    // p_slice/t_slice point into p/t which are owned.
    let common_prefix = remove_common_prefix(&mut p_slice, &mut t_slice);
    if p_slice.is_empty() || t_slice.is_empty() {
        let sim = jaro_calculate_similarity(s1.len(), s2.len(), common_prefix, 0);
        return if sim >= score_cutoff { sim } else { 0.0 };
    }

    let p_len_orig = s1.len();
    let t_len_orig = s2.len();
    let mut common_chars = common_prefix;
    let mut transpositions = 0usize;

    if p_slice.len() <= 64 && t_slice.len() <= 64 {
        let pm = PatternMatchVector::from_slice(p_slice);
        let (p_flag, t_flag) = flag_similar_characters_word(&pm, p_slice, t_slice, bound);
        common_chars += popcount(p_flag) as usize;
        if !jaro_common_char_filter_ok(p_len_orig, t_len_orig, common_chars, score_cutoff) {
            return 0.0;
        }
        transpositions = count_transpositions_word(&pm, t_slice, p_flag, t_flag);
    } else {
        let pm = BlockPatternMatchVector::from_slice(p_slice);
        let (p_flags, t_flags) = flag_similar_characters_block(&pm, p_slice.len(), t_slice, bound);
        let flagged_chars = count_common_chars_block(&p_flags);
        common_chars += flagged_chars;
        if !jaro_common_char_filter_ok(p_len_orig, t_len_orig, common_chars, score_cutoff) {
            return 0.0;
        }
        transpositions =
            count_transpositions_block(&pm, t_slice, &p_flags, &t_flags, flagged_chars);
    }

    let sim = jaro_calculate_similarity(p_len_orig, t_len_orig, common_chars, transpositions);
    if sim >= score_cutoff {
        sim
    } else {
        0.0
    }
}

#[inline]
fn jaro_calculate_similarity(
    p_len: usize,
    t_len: usize,
    common_chars: usize,
    transpositions: usize,
) -> f64 {
    let transp = (transpositions / 2) as f64;
    let mut sim = 0.0;
    sim += (common_chars as f64) / (p_len as f64);
    sim += (common_chars as f64) / (t_len as f64);
    sim += ((common_chars as f64) - transp) / (common_chars as f64);
    sim / 3.0
}

fn flag_similar_characters_word<T: Copy + ToKey>(
    pm: &PatternMatchVector,
    _p: &[T],
    t: &[T],
    bound: usize,
) -> (u64, u64) {
    let mut p_flag = 0u64;
    let mut t_flag = 0u64;
    let mut bound_mask: u64 = if bound + 1 < 64 {
        (1u64 << (bound + 1)) - 1
    } else {
        u64::MAX
    };
    for (j_pos, ch) in t.iter().copied().enumerate() {
        let ch_key = ch.to_key() as u32;
        let pm_j = pm.get(0, ch_key) & bound_mask & !p_flag;
        p_flag |= blsi(pm_j);
        t_flag |= (if pm_j != 0 { 1u64 } else { 0u64 }) << j_pos;
        if j_pos < bound.min(t.len() - 1) {
            bound_mask = bound_mask.wrapping_shl(1) | 1;
        } else {
            bound_mask = bound_mask.wrapping_shl(1);
        }
    }
    (p_flag, t_flag)
}

fn count_transpositions_word<T: Copy + ToKey>(
    pm: &PatternMatchVector,
    t: &[T],
    p_flag: u64,
    t_flag: u64,
) -> usize {
    let mut trans = 0usize;
    let mut p = p_flag;
    let mut tf = t_flag;
    while tf != 0 {
        let pattern_flag_mask = blsi(p);
        let pos = countr_zero(tf);
        let ch = if (pos as usize) < t.len() {
            t[pos as usize].to_key() as u32
        } else {
            continue;
        };
        trans += (pm.get(0, ch) & pattern_flag_mask == 0) as usize;
        tf = blsr(tf);
        p ^= pattern_flag_mask;
    }
    trans
}

/// Flags the characters of `p` (via its `BlockPatternMatchVector`) that
/// participate in a Jaro match against `t`, for the `p.len() > 64 ||
/// t.len() > 64` path. Mirrors the semantics of the C++
/// `flag_similar_characters_block` (a windowed, bit-parallel version of the
/// same search the naive `rapidfuzz_reference::jaro_similarity` performs):
/// for each position `j` in `t`, scan the window `[j - bound, j + bound]`
/// (clipped to `p`'s range) for the first unflagged position in `p` whose
/// character matches `t[j]`, scanning word-by-word (ascending) and, within a
/// word, lowest-bit-first — which visits candidate positions in the same
/// left-to-right order as the naive linear scan.
///
/// This previously shipped as a stub that always returned all-zero flag
/// vectors (silently dropping every candidate outside the O(1) common-prefix
/// already stripped by the caller), which made `jaro_similarity` collapse to
/// `0.0` for any pair where either input exceeds 64 chars post-prefix-strip.
fn flag_similar_characters_block<T: Copy + ToKey>(
    pm: &BlockPatternMatchVector,
    p_len: usize,
    t: &[T],
    bound: usize,
) -> (Vec<u64>, Vec<u64>) {
    let p_words = (p_len + 63) / 64;
    let t_words = (t.len() + 63) / 64;
    let mut p_flags = vec![0u64; p_words.max(1)];
    let mut t_flags = vec![0u64; t_words.max(1)];

    for (j, ch) in t.iter().copied().enumerate() {
        let ch_key = ch.to_key() as u32;
        let lowlim = j.saturating_sub(bound);
        let hilim = (j + bound).min(p_len - 1);
        if lowlim > hilim {
            continue;
        }
        let first_word = lowlim / 64;
        let last_word = hilim / 64;
        for word in first_word..=last_word {
            let word_lo = word * 64;
            let word_hi = word_lo + 63;
            let rel_lo = lowlim.saturating_sub(word_lo);
            let rel_hi = hilim.min(word_hi) - word_lo;
            let mask = if rel_hi >= 63 {
                u64::MAX << rel_lo
            } else {
                ((1u64 << (rel_hi + 1)) - 1) & (u64::MAX << rel_lo)
            };
            let candidates = pm.get(word, ch_key) & mask & !p_flags[word];
            if candidates != 0 {
                let bit = candidates.trailing_zeros();
                p_flags[word] |= 1u64 << bit;
                t_flags[j / 64] |= 1u64 << (j % 64);
                break;
            }
        }
    }
    (p_flags, t_flags)
}

fn count_common_chars_block(p_flags: &[u64]) -> usize {
    p_flags.iter().map(|w| popcount(*w) as usize).sum()
}

fn count_transpositions_block<T: Copy + ToKey>(
    pm: &BlockPatternMatchVector,
    t: &[T],
    p_flags: &[u64],
    t_flags: &[u64],
    flagged_chars: usize,
) -> usize {
    let mut trans = 0usize;
    let mut text_word = 0usize;
    let mut pattern_word = 0usize;
    let mut t_flag = t_flags[text_word];
    let mut p_flag = p_flags[pattern_word];
    let mut left = flagged_chars;
    let mut t_pos = 0usize;
    while left > 0 {
        while t_flag == 0 {
            text_word += 1;
            t_pos += 64;
            if text_word < t_flags.len() {
                t_flag = t_flags[text_word];
            } else {
                t_flag = 0;
            }
        }
        while t_flag != 0 {
            while p_flag == 0 {
                pattern_word += 1;
                if pattern_word < p_flags.len() {
                    p_flag = p_flags[pattern_word];
                } else {
                    p_flag = 0;
                }
            }
            let pattern_flag_mask = blsi(p_flag);
            let pos = countr_zero(t_flag);
            let abs_pos = t_pos + pos as usize;
            if abs_pos < t.len() {
                let ch = t[abs_pos].to_key() as u32;
                trans += (pm.get(pattern_word, ch) & pattern_flag_mask == 0) as usize;
            }
            t_flag = blsr(t_flag);
            p_flag ^= pattern_flag_mask;
            left -= 1;
        }
    }
    trans
}
