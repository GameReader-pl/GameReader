//! The per-ROI colour gate ("signal mask"): a frame is OCR'd only when enough
//! of the ROI is painted in the subtitle colours.
//!
//! Every field added after the original `{ signals, combinator,
//! min_signal_pixels }` / `{ color, tolerance }` shape is optional
//! (`#[serde(default)]`), so an older app reading a newer preset ignores them
//! and applies the original gate; writers keep the legacy fields meaningful.

mod config;
mod error;
mod hsv_tolerance;
mod mask_variant;
mod outline_rule;
mod subtitle_signal;

pub use config::{SignalCombinator, SubtitleDetectionConfig};
pub use error::SignalDetectionError;
pub use hsv_tolerance::{Hsv, HsvTolerance, MAX_HUE_TOLERANCE};
pub use mask_variant::{
    MaskTerm, MaskVariant, TermProblem, MAX_MASK_TERMS, MAX_MASK_VARIANTS, MAX_VARIANT_SIGNALS,
};
pub use outline_rule::{luma, OutlineRule, MAX_OUTLINE_RADIUS};
pub use subtitle_signal::SubtitleSignal;
