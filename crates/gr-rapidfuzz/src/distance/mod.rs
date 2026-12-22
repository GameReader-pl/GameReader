//! Distance metrics — every algorithm in the C++ `rapidfuzz/distance/`
//! sub-tree, ported as plain functions + `Cached*` structs.

pub mod damerau_levenshtein;
pub mod hamming;
pub mod indel;
pub mod jaro;
pub mod jaro_winkler;
pub mod lcs_seq;
pub mod levenshtein;
pub mod osa;
pub mod postfix;
pub mod prefix;

pub use damerau_levenshtein::{
    damerau_levenshtein_distance, damerau_levenshtein_normalized_distance,
    damerau_levenshtein_normalized_similarity, damerau_levenshtein_similarity,
    CachedDamerauLevenshtein,
};
pub use hamming::{
    hamming_distance, hamming_editops, hamming_normalized_distance, hamming_normalized_similarity,
    hamming_similarity, CachedHamming,
};
pub use indel::{
    indel_distance, indel_normalized_distance, indel_normalized_similarity, indel_similarity,
    CachedIndel,
};
pub use jaro::{jaro_similarity, CachedJaro};
pub use jaro_winkler::{jaro_winkler_similarity, CachedJaroWinkler};
pub use lcs_seq::{lcs_seq_editops, lcs_seq_similarity, CachedLCSseq};
pub use levenshtein::{
    levenshtein_distance, levenshtein_editops, levenshtein_normalized_distance,
    levenshtein_normalized_similarity, levenshtein_similarity, CachedLevenshtein,
};
pub use osa::{
    osa_distance, osa_normalized_distance, osa_normalized_similarity, osa_similarity, CachedOSA,
};
pub use postfix::{
    postfix_distance, postfix_normalized_similarity, postfix_similarity, CachedPostfix,
};
pub use prefix::{prefix_distance, prefix_normalized_similarity, prefix_similarity, CachedPrefix};
