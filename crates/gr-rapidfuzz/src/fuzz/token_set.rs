//! `fuzz::token_set_ratio` and `fuzz::partial_token_set_ratio`. Set-based
//! token matching: compute the symmetric set difference of `s1` / `s2`
//! tokens, then ratio over the differences and over `(intersection +
//! difference)` alignments.

use crate::common::{norm_distance, score_cutoff_to_distance};
use crate::details::pattern_match_vector::ToKey;
use crate::details::splitted_sentence::{set_decomposition, sorted_split, SplittedSentenceView};
use crate::distance::indel::indel_distance;
use crate::fuzz::ratio::ratio;
use crate::fuzz::token_sort::token_sort_ratio;

/// `token_set_ratio(s1, s2)` — returns `0.0..=100.0`.
pub fn token_set_ratio(s1: &str, s2: &str) -> f64 {
    let a = sorted_split(s1);
    let b = sorted_split(s2);
    token_set_ratio_inner(a, b)
}

fn token_set_ratio_inner<'a>(a: SplittedSentenceView<'a>, b: SplittedSentenceView<'a>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let decomposition = set_decomposition(&a, &b);
    let intersect = decomposition.intersection;
    let diff_ab = decomposition.difference_ab;
    let diff_ba = decomposition.difference_ba;
    if !intersect.is_empty() && (diff_ab.is_empty() || diff_ba.is_empty()) {
        return 100.0;
    }
    let diff_ab_joined = diff_ab.join();
    let diff_ba_joined = diff_ba.join();
    let ab_len = diff_ab_joined.chars().count();
    let ba_len = diff_ba_joined.chars().count();
    let sect_len = intersect.size();
    let sect_ab_len = sect_len + if sect_len > 0 { 1 } else { 0 } + ab_len;
    let sect_ba_len = sect_len + if sect_len > 0 { 1 } else { 0 } + ba_len;
    let cutoff_distance = score_cutoff_to_distance(0.0, sect_ab_len + sect_ba_len);
    let da: Vec<char> = diff_ab_joined.chars().collect();
    let db: Vec<char> = diff_ba_joined.chars().collect();
    let dist = indel_distance(&da, &db, cutoff_distance);
    let mut result = 0.0;
    if dist <= cutoff_distance {
        result = norm_distance(dist, sect_ab_len + sect_ba_len, 0.0);
    }
    if sect_len == 0 {
        return result;
    }
    let sect_ab_dist = if sect_len > 0 { 1 } else { 0 } + ab_len;
    let sect_ab_ratio = norm_distance(sect_ab_dist, sect_len + sect_ab_len, 0.0);
    let sect_ba_dist = if sect_len > 0 { 1 } else { 0 } + ba_len;
    let sect_ba_ratio = norm_distance(sect_ba_dist, sect_len + sect_ba_len, 0.0);
    result.max(sect_ab_ratio).max(sect_ba_ratio)
}

/// Cached `token_set_ratio`.
#[derive(Clone)]
pub struct CachedTokenSetRatio {
    tokens_s1: Vec<String>,
}

impl CachedTokenSetRatio {
    pub fn new(s1: &str) -> Self {
        let mut t = sorted_split(s1);
        t.dedupe();
        Self {
            tokens_s1: t.words().iter().map(|w| w.to_string()).collect(),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        let b = sorted_split(s2);
        let a_view = SplittedSentenceView::new(
            self.tokens_s1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        token_set_ratio_inner(a_view, b)
    }
}

/// `partial_token_set_ratio(s1, s2)` — short-circuits on a common token.
pub fn partial_token_set_ratio(s1: &str, s2: &str) -> f64 {
    let a = sorted_split(s1);
    let b = sorted_split(s2);
    partial_token_set_ratio_inner(a, b)
}

fn partial_token_set_ratio_inner<'a>(
    a: SplittedSentenceView<'a>,
    b: SplittedSentenceView<'a>,
) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let decomposition = set_decomposition(&a, &b);
    if !decomposition.intersection.is_empty() {
        return 100.0;
    }
    let da: Vec<char> = decomposition.difference_ab.join().chars().collect();
    let db: Vec<char> = decomposition.difference_ba.join().chars().collect();
    crate::fuzz::partial_ratio::partial_ratio(&da, &db)
}

/// Cached `partial_token_set_ratio`.
#[derive(Clone)]
pub struct CachedPartialTokenSetRatio {
    tokens_s1: Vec<String>,
}

impl CachedPartialTokenSetRatio {
    pub fn new(s1: &str) -> Self {
        let mut t = sorted_split(s1);
        t.dedupe();
        Self {
            tokens_s1: t.words().iter().map(|w| w.to_string()).collect(),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        let b = sorted_split(s2);
        let a_view = SplittedSentenceView::new(
            self.tokens_s1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        partial_token_set_ratio_inner(a_view, b)
    }
}

// Silence unused-import warning when ratio is not used.
#[allow(dead_code)]
fn _ratio_used(s1: &str, s2: &str) -> f64 {
    ratio(
        s1.chars().collect::<Vec<_>>().as_slice(),
        s2.chars().collect::<Vec<_>>().as_slice(),
    )
}
#[allow(dead_code)]
fn _tsr_used(s1: &str, s2: &str) -> f64 {
    token_sort_ratio::<char>(s1, s2)
}
#[allow(dead_code)]
fn _to_key_used<T: ToKey>() {}
