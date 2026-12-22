//! Higher-level scorers built on top of the `distance::*` primitives. Each
//! file owns one scorer and its `Cached*` variant.

pub mod partial_ratio;
pub mod qratio;
pub mod ratio;
pub mod token_ratio;
pub mod token_set;
pub mod token_sort;
pub mod wratio;

pub use partial_ratio::{partial_ratio, partial_ratio_alignment, CachedPartialRatio};
pub use qratio::{qratio, CachedQRatio};
pub use ratio::{ratio, CachedRatio};
pub use token_ratio::{
    partial_token_ratio, token_ratio, CachedPartialTokenRatio, CachedTokenRatio,
};
pub use token_set::{
    partial_token_set_ratio, token_set_ratio, CachedPartialTokenSetRatio, CachedTokenSetRatio,
};
pub use token_sort::{
    partial_token_sort_ratio, token_sort_ratio, CachedPartialTokenSortRatio, CachedTokenSortRatio,
};
pub use wratio::{wratio, CachedWRatio};
