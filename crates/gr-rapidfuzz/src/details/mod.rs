//! Internal helpers shared by the `distance::*` and `fuzz::*` modules. The
//! naming and grouping mirrors `rapidfuzz/details/*.hpp` 1:1.
//!
//! The port avoids the C++ `Range<Iter>` template: slice-based algorithms
//! take `&[T]` directly (which is `Copy` and supports all the `Range` ops:
//! `size`, slicing, random-access indexing). For the few iterator-based
//! helpers (sorted_split etc.) we use real Rust `Iterator`s with `Peekable`
//! adapters.

pub mod affix;
pub mod char_set;
pub mod growing_hashmap;
pub mod metrics;
pub mod pattern_match_vector;
pub mod splitted_sentence;

pub use affix::{remove_common_affix, remove_common_prefix, remove_common_suffix};
pub use char_set::CharSet;
pub use growing_hashmap::{GrowingHashmap, HybridGrowingHashmap};
pub use metrics::{BitMatrix, ShiftedBitMatrix};
pub use pattern_match_vector::{BlockPatternMatchVector, PatternMatchVector};
pub use splitted_sentence::{sorted_split, DecomposedSet, SplittedSentenceView};

use crate::common::abs_diff;

/// `is_space` predicate for `u8` (1-byte dispatch). The C++ library uses two
/// dispatch tables; the 1-byte table is:
///   0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x1C, 0x1D, 0x1E, 0x1F, 0x20
#[inline]
pub fn is_space_byte(ch: u8) -> bool {
    matches!(
        ch,
        0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x1C | 0x1D | 0x1E | 0x1F | 0x20
    )
}

/// `is_space` predicate for `char`. Mirrors the C++ 2-byte dispatch table
/// (tab/LF/VT/FF/CR/FS/GS/RS/US/SP + U+0085 + NBSP + general Zs).
#[inline]
pub fn is_space_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0009
            | 0x000A
            | 0x000B
            | 0x000C
            | 0x000D
            | 0x001C
            | 0x001D
            | 0x001E
            | 0x001F
            | 0x0020
            | 0x0085
            | 0x00A0
            | 0x1680
            | 0x2000
            | 0x2001
            | 0x2002
            | 0x2003
            | 0x2004
            | 0x2005
            | 0x2006
            | 0x2007
            | 0x2008
            | 0x2009
            | 0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

/// Re-export `abs_diff` so callers in `details` can use it.
#[inline]
pub fn abs_diff_detail(a: usize, b: usize) -> usize {
    abs_diff(a, b)
}

/// `Range::remove_prefix` analogue — drops the first `n` items by slicing.
#[inline]
pub fn skip_prefix<T>(data: &[T], n: usize) -> &[T] {
    let end = n.min(data.len());
    &data[end..]
}

/// `Range::remove_suffix` analogue.
#[inline]
pub fn skip_suffix<T>(data: &[T], n: usize) -> &[T] {
    let end = data.len().saturating_sub(n);
    &data[..end]
}
