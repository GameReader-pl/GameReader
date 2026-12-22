use std::ops::ControlFlow;

use gr_core::{SignalCombinator, SubtitleDetectionConfig};
use image::DynamicImage;

use super::pixels::Pixels;
use super::rgba::with_rgba;
use super::variants::Terms;

/// Why the gate let a frame through or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalVerdict {
    /// Enough subtitle-coloured pixels and no ceiling crossed.
    Pass,
    /// Too few matching pixels (under `All`: at least one signal short).
    BelowFloor,
    /// The signal at this index covers more of the ROI than its `max_ratio`.
    AboveCeiling {
        /// Index into `signals`.
        signal: usize,
    },
    /// The configuration has variants and none of them holds; see
    /// [`SignalEvaluation::variants`] for which term failed.
    NoVariant,
}

/// One term of one variant, as measured on a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermEvaluation {
    /// Pixels matching any of the term's signals (exclusions removed).
    pub count: u32,
    /// The term's floor in pixels.
    pub floor: u32,
    /// The term's ceiling in pixels, if it has one.
    pub ceiling: Option<u32>,
}

impl TermEvaluation {
    /// `true` when `count` lies within `[floor, ceiling]`.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.count >= self.floor && self.ceiling.is_none_or(|c| self.count <= c)
    }
}

/// One variant as measured on a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantEvaluation {
    /// Its terms, in order.
    pub terms: Vec<TermEvaluation>,
}

impl VariantEvaluation {
    /// `true` when every term holds.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.terms.iter().all(TermEvaluation::holds)
    }
}

/// A full-scan account of one frame under a [`SubtitleDetectionConfig`], for
/// diagnostics (the preset editor, debug logs). The hot path uses
/// [`super::passes_fast`] instead; both reach the same verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalEvaluation {
    /// Matching pixels per signal, in `signals` order, excluded colours
    /// already removed.
    pub per_signal: Vec<u32>,
    /// Pixels matching at least one signal (excluded colours removed).
    pub union: u32,
    /// Pixels ignored because they match an `exclude` colour.
    pub excluded: u32,
    /// Pixels in the ROI.
    pub total: u32,
    /// The floor in pixels for this ROI size (`min_ratio` applied). Not
    /// used for the verdict when the configuration has variants.
    pub floor: u32,
    /// Per-signal ceilings in pixels (`None` where a signal has none).
    pub ceilings: Vec<Option<u32>>,
    /// Per-variant term counts; empty without variants.
    pub variants: Vec<VariantEvaluation>,
    /// The gate's decision.
    pub verdict: SignalVerdict,
}

/// Scans every pixel of `img` and reports counts plus the verdict.
#[must_use]
pub fn evaluate(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> SignalEvaluation {
    let total = img.width().saturating_mul(img.height());
    let floor = cfg.floor_pixels(total);
    let ceilings: Vec<Option<u32>> = cfg
        .signals
        .iter()
        .map(|s| SubtitleDetectionConfig::ceiling_pixels(s, total))
        .collect();
    let terms = Terms::compile(cfg, total);
    let mut term_counts = vec![0_u32; terms.len()];
    let mut per_signal = vec![0_u32; cfg.signals.len()];
    let mut union = 0_u32;
    let mut excluded = 0_u32;

    if !cfg.signals.is_empty() || !cfg.exclude.is_empty() {
        with_rgba(img, |rgba| {
            let pixels = Pixels::new(rgba);
            let _: ControlFlow<()> = pixels.scan(|x, y, rgb| {
                let [r, g, b] = rgb;
                if cfg.is_excluded(r, g, b) {
                    excluded += 1;
                    return ControlFlow::Continue(());
                }
                let mut hits = 0_u64;
                for (i, (count, signal)) in per_signal.iter_mut().zip(&cfg.signals).enumerate() {
                    if pixels.hits(signal, x, y, rgb) {
                        *count += 1;
                        hits |= Terms::bit(i);
                    }
                }
                if hits != 0 {
                    union += 1;
                    terms.count(hits, &mut term_counts);
                }
                ControlFlow::Continue(())
            });
        });
    }

    let variants = terms.evaluations(&term_counts);
    let verdict = verdict(cfg, &per_signal, union, floor, &ceilings, &variants);
    SignalEvaluation {
        per_signal,
        union,
        excluded,
        total,
        floor,
        ceilings,
        variants,
        verdict,
    }
}

fn verdict(
    cfg: &SubtitleDetectionConfig,
    per_signal: &[u32],
    union: u32,
    floor: u32,
    ceilings: &[Option<u32>],
    variants: &[VariantEvaluation],
) -> SignalVerdict {
    let crossed = per_signal
        .iter()
        .zip(ceilings)
        .position(|(count, ceiling)| ceiling.is_some_and(|c| *count > c));
    if let Some(signal) = crossed {
        return SignalVerdict::AboveCeiling { signal };
    }
    if !cfg.variants.is_empty() {
        return if variants.iter().any(VariantEvaluation::holds) {
            SignalVerdict::Pass
        } else {
            SignalVerdict::NoVariant
        };
    }
    if floor == 0 {
        return SignalVerdict::Pass;
    }
    let floor_met = match cfg.combinator {
        // No signals means nothing can match; only a zero floor passes.
        _ if per_signal.is_empty() => false,
        SignalCombinator::Any => union >= floor,
        SignalCombinator::All => per_signal.iter().all(|count| *count >= floor),
    };
    if floor_met {
        SignalVerdict::Pass
    } else {
        SignalVerdict::BelowFloor
    }
}

impl SignalVerdict {
    /// `true` for [`SignalVerdict::Pass`].
    #[must_use]
    pub fn is_pass(self) -> bool {
        matches!(self, Self::Pass)
    }
}
