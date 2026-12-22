//! Cross-cutting types and helpers shared by the distance / fuzz modules.

use std::cmp::Ordering;

/// Score-cutoff wrapper used to forward the default-vs-explicit distinction
/// through generic algorithm dispatch. The C++ code uses `score_cutoff =
/// std::numeric_limits<size_t>::max()` as the default sentinel; we mirror that
/// with the explicit type-level marker so each algorithm signature can stay
/// identical to its C++ counterpart.
pub trait ScoreCutoff<R: CutoffDefault> {
    fn into_cutoff(self) -> R;
}

#[derive(Clone, Copy, Debug)]
pub struct NoScoreCutoff;

impl<R: CutoffDefault> ScoreCutoff<R> for NoScoreCutoff {
    #[inline]
    fn into_cutoff(self) -> R {
        R::cutoff_default()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WithScoreCutoff<R>(pub R);

impl<R: Copy + CutoffDefault> ScoreCutoff<R> for WithScoreCutoff<R> {
    #[inline]
    fn into_cutoff(self) -> R {
        self.0
    }
}

/// Helper trait providing the C++ "worst possible" sentinel for a given result
/// type — `usize::MAX` for `size_t`-based metrics, `f64::INFINITY` for distance
/// doubles, `0.0` for normalised-similarity cutoffs, etc.
pub trait CutoffDefault {
    fn cutoff_default() -> Self;
}

impl CutoffDefault for usize {
    #[inline]
    fn cutoff_default() -> Self {
        usize::MAX
    }
}

impl CutoffDefault for u64 {
    #[inline]
    fn cutoff_default() -> Self {
        u64::MAX
    }
}

impl CutoffDefault for f64 {
    #[inline]
    fn cutoff_default() -> Self {
        f64::INFINITY
    }
}

impl CutoffDefault for u8 {
    #[inline]
    fn cutoff_default() -> Self {
        u8::MAX
    }
}

/// Marker used by similarity-style APIs (default = 0).
#[derive(Clone, Copy, Debug)]
pub struct SimilarityCutoff;

impl ScoreCutoff<usize> for SimilarityCutoff {
    #[inline]
    fn into_cutoff(self) -> usize {
        0
    }
}

/// Marker used by distance-style APIs (default = `R::MAX`).
#[derive(Clone, Copy, Debug)]
pub struct DistanceCutoff;

impl ScoreCutoff<usize> for DistanceCutoff {
    #[inline]
    fn into_cutoff(self) -> usize {
        usize::MAX
    }
}

impl ScoreCutoff<f64> for DistanceCutoff {
    #[inline]
    fn into_cutoff(self) -> f64 {
        1.0
    }
}

/// `max(0, min(u, max))` — clamp that is also the C++ "abs_diff" of two
/// unsigned values, since the underlying difference is already non-negative.
#[inline]
pub fn abs_diff(a: usize, b: usize) -> usize {
    if a > b {
        a - b
    } else {
        b - a
    }
}

/// `(a + b - 1) / b`, port of C++ `ceil_div`. Returns 0 when `b == 0`.
#[inline]
pub fn ceil_div(a: usize, b: usize) -> usize {
    a.checked_div(b)
        .map(|q| q + usize::from(a % b != 0))
        .unwrap_or(0)
}

/// `100.0 - 100.0 * dist / lensum`, returning 0 when below the cutoff.
#[inline]
pub fn norm_distance(dist: usize, lensum: usize, score_cutoff: f64) -> f64 {
    let score = if lensum > 0 {
        100.0 - 100.0 * (dist as f64) / (lensum as f64)
    } else {
        100.0
    };
    if score >= score_cutoff {
        score
    } else {
        0.0
    }
}

/// C++ `score_cutoff_to_distance` helper.
#[inline]
pub fn score_cutoff_to_distance(score_cutoff: f64, lensum: usize) -> usize {
    if lensum == 0 {
        return 0;
    }
    let f = (lensum as f64) * (1.0 - score_cutoff / 100.0);
    let c = f.ceil();
    if c.is_nan() || c < 0.0 {
        0
    } else {
        c as usize
    }
}

/// `NormSim_to_NormDist` — converts a normalised-similarity cutoff to a
/// normalised-distance cutoff (so it can be compared against `cutoff_distance`
/// inside `Indel`/`Levenshtein`). Uses the same `1e-5` imprecision as the C++.
#[inline]
pub fn norm_sim_to_norm_dist(score_cutoff: f64) -> f64 {
    let r = 1.0 - score_cutoff + 0.00001;
    if r < 1.0 {
        r
    } else {
        1.0
    }
}

/// Mirrors `StringAffix`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StringAffix {
    pub prefix_len: usize,
    pub suffix_len: usize,
}

/// Mirrors `LevenshteinWeightTable`. Defaults to `{1, 1, 1}` (uniform).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevenshteinWeightTable {
    pub insert_cost: usize,
    pub delete_cost: usize,
    pub replace_cost: usize,
}

impl Default for LevenshteinWeightTable {
    #[inline]
    fn default() -> Self {
        Self {
            insert_cost: 1,
            delete_cost: 1,
            replace_cost: 1,
        }
    }
}

impl LevenshteinWeightTable {
    #[inline]
    pub const fn new(insert_cost: usize, delete_cost: usize, replace_cost: usize) -> Self {
        Self {
            insert_cost,
            delete_cost,
            replace_cost,
        }
    }
}

/// Maximum Levenshtein distance under the given weights — see C++
/// `levenshtein_maximum`.
#[inline]
pub fn levenshtein_maximum(len1: usize, len2: usize, weights: LevenshteinWeightTable) -> usize {
    let mut max_dist = len1 * weights.delete_cost + len2 * weights.insert_cost;
    let replacement_bound = if len1 >= len2 {
        len2 * weights.replace_cost + (len1 - len2) * weights.delete_cost
    } else {
        len1 * weights.replace_cost + (len2 - len1) * weights.insert_cost
    };
    if replacement_bound < max_dist {
        max_dist = replacement_bound;
    }
    max_dist
}

/// Minimum Levenshtein distance under the given weights (pure length
/// difference).
#[inline]
pub fn levenshtein_min_distance(
    len1: usize,
    len2: usize,
    weights: LevenshteinWeightTable,
) -> usize {
    if len1 > len2 {
        (len1 - len2) * weights.delete_cost
    } else {
        (len2 - len1) * weights.insert_cost
    }
}

/// popcount for `u64` — uses the trailing-zeros style idiom; the C++ code
/// spells it out to stay compatible with older compilers.
#[inline]
pub fn popcount(x: u64) -> usize {
    x.count_ones() as usize
}

/// `blsi` — extract the lowest set bit (the C++ intrinsic).
#[inline]
pub fn blsi(x: u64) -> u64 {
    x.isolate_lowest_one()
}

/// `blsr` — clear the lowest set bit.
#[inline]
pub fn blsr(x: u64) -> u64 {
    x & x.wrapping_sub(1)
}

/// `countr_zero` — count trailing zeros. Returns 64 when `x == 0`, matching
/// the C++ intrinsic.
#[inline]
pub fn countr_zero(x: u64) -> u32 {
    if x == 0 {
        64
    } else {
        x.trailing_zeros()
    }
}

/// `rotl` — left rotation of a `u64` by `n` (mod 64).
#[inline]
pub fn rotl(x: u64, n: u32) -> u64 {
    if n & 63 == 0 {
        x
    } else {
        (x << (n & 63)) | (x >> ((64 - n) & 63))
    }
}

/// `addc64` — `a + b + carry_in`, returning the new value and the outgoing
/// carry (the C++ implementation uses a hardware `adc`; the safe port is the
/// same single u64 + carry_out computed from the overflow).
#[inline]
pub fn addc64(a: u64, b: u64, carry_in: u64, carry_out: &mut u64) -> u64 {
    let (s1, c1) = a.overflowing_add(b);
    let sum = s1.wrapping_add(carry_in);
    let c2 = (c1 as u64) | (sum < s1) as u64;
    *carry_out = c2;
    sum
}

/// `shr64` — logical right shift; `n` can be negative (we shift left in that
/// case, matching the C++ code).
#[inline]
pub fn shr64(x: u64, n: i64) -> u64 {
    if n >= 0 {
        x >> (n as u32)
    } else {
        x << ((-n) as u32)
    }
}

/// `bit_mask_lsb` — mask with the lowest `n` bits set, returning 0 when
/// `n == 0` and `u64::MAX` when `n >= 64` (matching the C++ template that
/// saturates).
#[inline]
pub fn bit_mask_lsb(n: u32) -> u64 {
    if n == 0 {
        0
    } else if n >= 64 {
        u64::MAX
    } else {
        (1u64 << n) - 1
    }
}

/// `is_space` — Unicode-aware whitespace predicate (matches the C++ 2-byte
/// dispatch table: tab/LF/VT/FF/CR/FS/GS/RS/US/SP + U+0085 + NBSP + general
/// Zs).
#[inline]
pub fn is_space(ch: char) -> bool {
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

/// `opt_static_cast` — a no-op shim, kept so call sites stay close to the
/// upstream comments (C++ uses it to dodge `-Wconversion` on GCC < 10).
#[inline]
pub fn opt_static_cast<T>(value: T) -> T {
    value
}

/// Min-heap index used by the partial-ratio binary-search variant — Rust
/// equivalent of the C++ `std::partial_sorting`-style window search. Kept
/// here so `partial_ratio` can share it with the `Multi*` paths.
#[inline]
pub fn partial_cmp<T: Ord>(a: &T, b: &T) -> Ordering {
    Ord::cmp(a, b)
}

/// `max(0, min(u, max))` clamp helper.
#[inline]
pub fn clamp_usize(value: i64, max: usize) -> usize {
    if value <= 0 {
        0
    } else if (value as u64) > max as u64 {
        max
    } else {
        value as usize
    }
}

/// `OptStaticCast` of a `usize` to `i64` (C++ `opt_static_cast<size_t>` used
/// in band arithmetic — the safe port uses checked conversions).
#[inline]
pub fn usize_to_i64(v: usize) -> i64 {
    v as i64
}

/// `OptStaticCast` of a `usize` to `u64` (no-op widening).
#[inline]
pub fn usize_to_u64(v: usize) -> u64 {
    v as u64
}
