//! `fuzz::wratio` — the FuzzyWuzzy weighted-ratio ladder. Uses
//! `partial_ratio` and `partial_token_ratio` to combine multiple views of the
//! comparison.

use crate::details::splitted_sentence::sorted_split;
use crate::fuzz::partial_ratio::partial_ratio;
use crate::fuzz::ratio::ratio;

const UNBASE_SCALE: f64 = 0.95;

/// `wratio(s1, s2)` — returns `0.0..=100.0`.
pub fn wratio(s1: &str, s2: &str) -> f64 {
    if s1.is_empty() || s2.is_empty() {
        return 0.0;
    }
    let len1 = s1.chars().count();
    let len2 = s2.chars().count();
    let len_ratio = if len1 > len2 {
        len1 as f64 / len2 as f64
    } else {
        len2 as f64 / len1 as f64
    };
    let s1_chars: Vec<char> = s1.chars().collect();
    let s2_chars: Vec<char> = s2.chars().collect();
    let mut end_ratio = ratio(&s1_chars, &s2_chars);
    if len_ratio < 1.5 {
        let mut score_cutoff = end_ratio.max(0.0) / UNBASE_SCALE;
        let tr = crate::fuzz::token_ratio::token_ratio(s1, s2);
        if tr * UNBASE_SCALE > end_ratio {
            end_ratio = tr * UNBASE_SCALE;
        }
        let _ = score_cutoff;
        return end_ratio;
    }
    let partial_scale = if len_ratio <= 8.0 { 0.9 } else { 0.6 };
    let mut score_cutoff = end_ratio / partial_scale;
    let pr = partial_ratio(&s1_chars, &s2_chars);
    if pr * partial_scale > end_ratio {
        end_ratio = pr * partial_scale;
    }
    score_cutoff = end_ratio / UNBASE_SCALE;
    let ptr = crate::fuzz::token_ratio::partial_token_ratio(s1, s2);
    if ptr * UNBASE_SCALE * partial_scale > end_ratio {
        end_ratio = ptr * UNBASE_SCALE * partial_scale;
    }
    end_ratio
}

/// Cached `wratio`.
#[derive(Clone)]
pub struct CachedWRatio {
    s1: String,
    s1_sorted: String,
    cached_partial_ratio: crate::fuzz::partial_ratio::CachedPartialRatio<char>,
}

impl CachedWRatio {
    pub fn new(s1: &str) -> Self {
        let s1_sorted = sorted_split(s1).join();
        let s1_chars: Vec<char> = s1.chars().collect();
        Self {
            s1: s1.to_string(),
            s1_sorted,
            cached_partial_ratio: crate::fuzz::partial_ratio::CachedPartialRatio::new(&s1_chars),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        if self.s1.is_empty() || s2.is_empty() {
            return 0.0;
        }
        let len1 = self.s1.chars().count();
        let len2 = s2.chars().count();
        let len_ratio = if len1 > len2 {
            len1 as f64 / len2 as f64
        } else {
            len2 as f64 / len1 as f64
        };
        let s2_chars: Vec<char> = s2.chars().collect();
        let mut end_ratio = self.cached_partial_ratio.cached_ratio.similarity(&s2_chars);
        if len_ratio < 1.5 {
            let tr = crate::fuzz::token_ratio::token_ratio(&self.s1, s2);
            if tr * UNBASE_SCALE > end_ratio {
                end_ratio = tr * UNBASE_SCALE;
            }
            return end_ratio;
        }
        let partial_scale = if len_ratio <= 8.0 { 0.9 } else { 0.6 };
        let pr = self.cached_partial_ratio.similarity(&s2_chars);
        if pr * partial_scale > end_ratio {
            end_ratio = pr * partial_scale;
        }
        let ptr = crate::fuzz::token_ratio::partial_token_ratio(&self.s1_sorted, s2);
        if ptr * UNBASE_SCALE * partial_scale > end_ratio {
            end_ratio = ptr * UNBASE_SCALE * partial_scale;
        }
        end_ratio
    }
}
