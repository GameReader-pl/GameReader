//! `Indel` — insertion / deletion distance (`(len1 + len2) - 2 * lcs`).
//!
//! Re-exports from `lcs_seq` so the file-layout in `AGENTS.md` matches the
//! plan, but the actual implementation lives in `lcs_seq.rs` because the C++
//! `Indel` metric is a thin wrapper over `LCSseq` (and the bit-parallel block
//! is shared).

pub use crate::distance::lcs_seq::{
    indel_distance, indel_normalized_distance, indel_normalized_similarity, indel_similarity,
    CachedIndel,
};
