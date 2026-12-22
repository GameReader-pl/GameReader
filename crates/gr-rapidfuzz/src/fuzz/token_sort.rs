//! `fuzz::token_sort_ratio` — split both inputs on whitespace, sort the
//! tokens alphabetically, then `ratio` over the joined strings.

use crate::details::pattern_match_vector::ToKey;
use crate::details::splitted_sentence::sorted_split;
use crate::fuzz::ratio::ratio;

/// Public `token_sort_ratio` — returns `0.0..=100.0`.
pub fn token_sort_ratio<T: Copy + PartialEq + ToKey>(s1: &str, s2: &str) -> f64 {
    let a = sorted_split(s1).join();
    let b = sorted_split(s2).join();
    ratio(
        a.chars().collect::<Vec<_>>().as_slice(),
        b.chars().collect::<Vec<_>>().as_slice(),
    )
}

/// Cached `token_sort_ratio` — pre-splits and sorts `s1` once.
#[derive(Clone)]
pub struct CachedTokenSortRatio {
    s1_sorted: String,
}

impl CachedTokenSortRatio {
    pub fn new(s1: &str) -> Self {
        Self {
            s1_sorted: sorted_split(s1).join(),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        let b = sorted_split(s2).join();
        ratio(
            self.s1_sorted.chars().collect::<Vec<_>>().as_slice(),
            b.chars().collect::<Vec<_>>().as_slice(),
        )
    }
}

/// `partial_token_sort_ratio` — like `token_sort_ratio` but uses
/// `partial_ratio` over the sorted forms.
pub fn partial_token_sort_ratio(s1: &str, s2: &str) -> f64 {
    let a = sorted_split(s1).join();
    let b = sorted_split(s2).join();
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    crate::fuzz::partial_ratio::partial_ratio(&ac, &bc)
}

/// Cached `partial_token_sort_ratio`.
#[derive(Clone)]
pub struct CachedPartialTokenSortRatio {
    s1_sorted: String,
}

impl CachedPartialTokenSortRatio {
    pub fn new(s1: &str) -> Self {
        Self {
            s1_sorted: sorted_split(s1).join(),
        }
    }

    pub fn similarity(&self, s2: &str) -> f64 {
        let b = sorted_split(s2).join();
        let ac: Vec<char> = self.s1_sorted.chars().collect();
        let bc: Vec<char> = b.chars().collect();
        crate::fuzz::partial_ratio::partial_ratio(&ac, &bc)
    }
}
