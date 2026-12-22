//! Stage-1 gate. Counts pixels whose RGB channels fall within `tolerance` of
//! each configured signal colour. Under `Any`, matches are unioned into a
//! single count. Under `All`, each signal is counted independently and the
//! gate only passes when every signal clears the floor on its own (the
//! matching pixels for different signals need not coincide — e.g. a
//! dark-background signal and a light-subtitle-text signal each need their
//! own presence in the frame). A frame below the floor is skipped entirely —
//! preprocess / inference never see it.
//!
//! The optional parts of [`SubtitleDetectionConfig`] refine that:
//! - `min_ratio` sets the floor as a share of the ROI instead of a pixel count;
//! - a signal's `max_ratio` caps it, so a frame where the subtitle colour
//!   floods the ROI (sky, snow, a white menu) is rejected;
//! - `exclude` colours never count for any signal;
//! - a signal's `tolerance_rgb` / `hsv` replaces the single-tolerance cube;
//! - a signal's `outline` counts a pixel only next to an outline pixel;
//! - `variants` replace the combinator and floor with alternatives: any
//!   variant holds when all its terms (signal sets with their own floor and
//!   optional ceiling) hold, e.g. "box AND white text" OR "box AND orange".
//!
//! Simple configurations use the legacy RGB cube test. A single colour
//! uses the same counter for both combinators.

mod evaluate;
mod extended;
mod legacy;
mod pixels;
mod rgba;
mod variants;

#[cfg(test)]
mod tests_extended;
#[cfg(test)]
mod tests_legacy;
#[cfg(test)]
mod tests_variants;

use gr_core::{SignalCombinator, SubtitleDetectionConfig};
use image::DynamicImage;

pub use evaluate::{evaluate, SignalEvaluation, SignalVerdict, TermEvaluation, VariantEvaluation};

/// Counts the pixels in `img` matching the configured signals under the
/// combinator. Returns `(matched_pixel_count, total_pixels)`.
///
/// For `Any`, `matched_pixel_count` is the union count. For `All`, it's the
/// smallest per-signal count (the bottleneck signal). Excluded colours are
/// never counted. Ceilings do not affect the count; see [`evaluate`] for the
/// full verdict.
#[must_use]
pub fn count(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> (u32, u32) {
    if cfg.is_legacy() {
        return legacy::count(img, cfg);
    }
    let evaluation = evaluate(img, cfg);
    let matched = match cfg.combinator {
        _ if !cfg.variants.is_empty() => evaluation.union,
        SignalCombinator::Any => evaluation.union,
        SignalCombinator::All => evaluation.per_signal.iter().copied().min().unwrap_or(0),
    };
    (matched, evaluation.total)
}

/// Counts, for each configured signal in `cfg.signals`, the number of pixels
/// in `img` matching it (excluded colours never count). Returns one `u32` per
/// signal, in the same order as `cfg.signals`; empty when no signals are
/// configured.
///
/// Combinator-independent: the per-signal pixel count does not depend on
/// `Any`/`All`. The combinator only influences the gate decision.
#[must_use]
pub fn count_per_signal(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> Vec<u32> {
    if cfg.is_legacy() {
        return legacy::count_per_signal(img, cfg);
    }
    evaluate(img, cfg).per_signal
}

/// Returns `true` iff the frame should pass the gate. Same verdict as
/// [`passes_fast`].
#[must_use]
pub fn passes(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> bool {
    passes_fast(img, cfg)
}

/// Gate verdict only, stopping as soon as it is settled.
///
/// This is the hot path: it runs on every ROI on every capture tick. Without
/// ceilings a frame carrying a subtitle usually settles within the first few
/// text rows; a signal with a ceiling needs the whole ROI scanned unless the
/// ceiling is crossed first, so ceilings cost a full scan only for the ROIs
/// that configure one. Agrees with [`evaluate`]'s verdict by construction.
#[must_use]
pub fn passes_fast(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> bool {
    if cfg.is_legacy() {
        legacy::passes_fast(img, cfg)
    } else if cfg.variants.is_empty() {
        extended::passes_fast(img, cfg)
    } else {
        variants::passes_fast(img, cfg)
    }
}

/// `true` when a pixel counts as subtitle ink for the whole-ROI fingerprint
/// of the hold gate: it matches a signal and no excluded colour. The hold gate
/// and this mask must agree on what "subtitle colour" means, or the gate
/// could hold on pixels the mask has been told to ignore. The colour model
/// (`tolerance_rgb`, `hsv`) applies; the outline rule does not, because it is
/// spatial and the fingerprint already compares where the ink lies.
#[must_use]
#[inline]
pub(crate) fn is_ink(cfg: &SubtitleDetectionConfig, r: u8, g: u8, b: u8) -> bool {
    cfg.signals.iter().any(|s| s.matches(r, g, b)) && !cfg.is_excluded(r, g, b)
}
