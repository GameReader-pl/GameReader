//! `fuzz::token_ratio` / `fuzz::partial_token_ratio` — `max` of multiple
//! ratio variants (sorted, set, partial, …).

use crate::common::{norm_distance, score_cutoff_to_distance};
use crate::details::splitted_sentence::{set_decomposition, sorted_split, SplittedSentenceView};
use crate::distance::indel::indel_distance;
use crate::fuzz::ratio::ratio;

/// `token_ratio(s1, s2)` — returns `0.0..=100.0`.
pub fn token_ratio(s1: &str, s2: &str) -> f64 {
    if s1.is_empty() || s2.is_empty() {
        return 0.0;
    }
    let a = sorted_split(s1);
    let b = sorted_split(s2);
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

    // The base ratio is over the *sorted-token* forms (`tokens_a.join()` /
    // `tokens_b.join()` upstream), not the original strings — a previous
    // version used the raw `s1`/`s2` chars here, which diverged from
    // `CachedTokenRatio::similarity` (which correctly uses the sorted
    // forms) for any input where token order differs between the two call
    // styles.
    let s1_sorted: Vec<char> = a.join().chars().collect();
    let s2_sorted: Vec<char> = b.join().chars().collect();
    let mut result = ratio(&s1_sorted, &s2_sorted);
    let cutoff_distance = score_cutoff_to_distance(result, sect_ab_len + sect_ba_len);
    let da: Vec<char> = diff_ab_joined.chars().collect();
    let db: Vec<char> = diff_ba_joined.chars().collect();
    let dist = indel_distance(&da, &db, cutoff_distance);
    if dist <= cutoff_distance {
        let alt = norm_distance(dist, sect_ab_len + sect_ba_len, 0.0);
        if alt > result {
            result = alt;
        }
    }
    if sect_len == 0 {
        return result;
    }
    let sect_ab_dist = if sect_len > 0 { 1 } else { 0 } + ab_len;
    let sect_ab_ratio = norm_distance(sect_ab_dist, sect_len + sect_ab_len, 0.0);
    if sect_ab_ratio > result {
        result = sect_ab_ratio;
    }
    let sect_ba_dist = if sect_len > 0 { 1 } else { 0 } + ba_len;
    let sect_ba_ratio = norm_distance(sect_ba_dist, sect_len + sect_ba_len, 0.0);
    if sect_ba_ratio > result {
        result = sect_ba_ratio;
    }
    result
}

/// Cached `token_ratio`.
#[derive(Clone)]
pub struct CachedTokenRatio {
    tokens_s1: Vec<String>,
    s1_sorted: String,
    cached_ratio_s1_sorted: crate::fuzz::ratio::CachedRatio<char>,
}

impl CachedTokenRatio {
    pub fn new(s1: &str) -> Self {
        let mut t = sorted_split(s1);
        t.dedupe();
        let s1_sorted = sorted_split(s1).join();
        let s1_sorted_chars: Vec<char> = s1_sorted.chars().collect();
        Self {
            tokens_s1: t.words().iter().map(|w| w.to_string()).collect(),
            cached_ratio_s1_sorted: crate::fuzz::ratio::CachedRatio::new(&s1_sorted_chars),
            s1_sorted,
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        if self.s1_sorted.is_empty() || s2.is_empty() {
            return 0.0;
        }
        let a_view = SplittedSentenceView::new(
            self.tokens_s1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        let b = sorted_split(s2);
        let decomposition = set_decomposition(&a_view, &b);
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
        let b_joined: Vec<char> = b.join().chars().collect();
        let mut result = self.cached_ratio_s1_sorted.similarity(&b_joined);
        let cutoff_distance = score_cutoff_to_distance(result, sect_ab_len + sect_ba_len);
        let da: Vec<char> = diff_ab_joined.chars().collect();
        let db: Vec<char> = diff_ba_joined.chars().collect();
        let dist = indel_distance(&da, &db, cutoff_distance);
        if dist <= cutoff_distance {
            let alt = norm_distance(dist, sect_ab_len + sect_ba_len, 0.0);
            if alt > result {
                result = alt;
            }
        }
        if sect_len == 0 {
            return result;
        }
        let sect_ab_dist = if sect_len > 0 { 1 } else { 0 } + ab_len;
        let sect_ab_ratio = norm_distance(sect_ab_dist, sect_len + sect_ab_len, 0.0);
        if sect_ab_ratio > result {
            result = sect_ab_ratio;
        }
        let sect_ba_dist = if sect_len > 0 { 1 } else { 0 } + ba_len;
        let sect_ba_ratio = norm_distance(sect_ba_dist, sect_len + sect_ba_len, 0.0);
        if sect_ba_ratio > result {
            result = sect_ba_ratio;
        }
        result
    }
}

/// `partial_token_ratio(s1, s2)` — short-circuits on a common token.
pub fn partial_token_ratio(s1: &str, s2: &str) -> f64 {
    if s1.is_empty() || s2.is_empty() {
        return 0.0;
    }
    let a = sorted_split(s1);
    let b = sorted_split(s2);
    let decomposition = set_decomposition(&a, &b);
    if !decomposition.intersection.is_empty() {
        return 100.0;
    }
    // As in `token_ratio`, the base score is `partial_ratio` over the
    // *sorted-token* forms (upstream's `tokens_a.join()` / `tokens_b.join()`),
    // not the raw `s1`/`s2` — otherwise this diverges from
    // `CachedPartialTokenRatio::similarity`, which already uses the sorted
    // forms.
    let ac: Vec<char> = a.join().chars().collect();
    let bc: Vec<char> = b.join().chars().collect();
    let mut result = crate::fuzz::partial_ratio::partial_ratio(&ac, &bc);
    let diff_ab = decomposition.difference_ab;
    let diff_ba = decomposition.difference_ba;
    if diff_ab.word_count() == a.word_count() && diff_ba.word_count() == b.word_count() {
        return result;
    }
    let da: Vec<char> = diff_ab.join().chars().collect();
    let db: Vec<char> = diff_ba.join().chars().collect();
    let alt = crate::fuzz::partial_ratio::partial_ratio(&da, &db);
    if alt > result {
        result = alt;
    }
    result
}

/// Cached `partial_token_ratio`.
#[derive(Clone)]
pub struct CachedPartialTokenRatio {
    tokens_s1: Vec<String>,
    s1_sorted: String,
}

impl CachedPartialTokenRatio {
    pub fn new(s1: &str) -> Self {
        let mut t = sorted_split(s1);
        t.dedupe();
        Self {
            tokens_s1: t.words().iter().map(|w| w.to_string()).collect(),
            s1_sorted: sorted_split(s1).join(),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        if self.s1_sorted.is_empty() || s2.is_empty() {
            return 0.0;
        }
        let a_view = SplittedSentenceView::new(
            self.tokens_s1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        let b = sorted_split(s2);
        let decomposition = set_decomposition(&a_view, &b);
        if !decomposition.intersection.is_empty() {
            return 100.0;
        }
        let ac: Vec<char> = self.s1_sorted.chars().collect();
        let bc: Vec<char> = b.join().chars().collect();
        let mut result = crate::fuzz::partial_ratio::partial_ratio(&ac, &bc);
        let diff_ab = decomposition.difference_ab;
        let diff_ba = decomposition.difference_ba;
        if diff_ab.word_count() == self.tokens_s1.len() && diff_ba.word_count() == b.word_count() {
            return result;
        }
        let da: Vec<char> = diff_ab.join().chars().collect();
        let db: Vec<char> = diff_ba.join().chars().collect();
        let alt = crate::fuzz::partial_ratio::partial_ratio(&da, &db);
        if alt > result {
            result = alt;
        }
        result
    }
}
