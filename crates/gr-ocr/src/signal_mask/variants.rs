//! Variants: the gate passes when any variant holds, and a variant holds when
//! each of its terms (a set of signals with its own floor and optional
//! ceiling) does. Every pixel's signal hits are folded into one `u64`, so a
//! term test is a single AND however many signals it names.

use std::ops::ControlFlow;

use gr_core::{SubtitleDetectionConfig, MAX_VARIANT_SIGNALS};
use image::DynamicImage;

use super::evaluate::{TermEvaluation, VariantEvaluation};
use super::pixels::Pixels;
use super::rgba::with_rgba;

struct Term {
    mask: u64,
    floor: u32,
    ceiling: Option<u32>,
    variant: usize,
}

/// Every term of every variant, flattened, with pixel bounds for one ROI size.
pub(super) struct Terms {
    terms: Vec<Term>,
    variants: usize,
}

impl Terms {
    pub(super) fn compile(cfg: &SubtitleDetectionConfig, total: u32) -> Self {
        let mut terms = Vec::new();
        for (variant, v) in cfg.variants.iter().enumerate() {
            for t in &v.terms {
                terms.push(Term {
                    mask: t.signal_mask(),
                    floor: t.floor_pixels(total),
                    ceiling: t.ceiling_pixels(total),
                    variant,
                });
            }
        }
        Self {
            terms,
            variants: cfg.variants.len(),
        }
    }

    /// The hit bit of signal `index`; signals past the limit (rejected by
    /// validation) belong to no term.
    #[inline]
    pub(super) fn bit(index: usize) -> u64 {
        if index < MAX_VARIANT_SIGNALS {
            1 << index
        } else {
            0
        }
    }

    pub(super) fn len(&self) -> usize {
        self.terms.len()
    }

    /// Adds one pixel whose signal hits are `hits` to every term it touches.
    #[inline]
    pub(super) fn count(&self, hits: u64, counts: &mut [u32]) {
        for (term, count) in self.terms.iter().zip(counts) {
            if hits & term.mask != 0 {
                *count += 1;
            }
        }
    }

    pub(super) fn evaluations(&self, counts: &[u32]) -> Vec<VariantEvaluation> {
        let mut variants = vec![VariantEvaluation { terms: Vec::new() }; self.variants];
        for (term, count) in self.terms.iter().zip(counts) {
            variants[term.variant].terms.push(TermEvaluation {
                count: *count,
                floor: term.floor,
                ceiling: term.ceiling,
            });
        }
        variants
    }
}

/// Gate verdict for a configuration with variants, stopping once settled:
/// a per-signal ceiling crossed, or every variant dead (a term over its
/// ceiling), fails at once; a variant whose floors are all met and that has
/// no ceilings left to cross passes at once.
pub(super) fn passes_fast(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> bool {
    let total = img.width().saturating_mul(img.height());
    let terms = Terms::compile(cfg, total);
    let ceilings: Vec<Option<u32>> = cfg
        .signals
        .iter()
        .map(|s| SubtitleDetectionConfig::ceiling_pixels(s, total))
        .collect();
    let signal_ceilings = ceilings.iter().any(Option::is_some);

    // Per variant: terms still under their floor, whether a term crossed its
    // ceiling, and whether any term has a ceiling (then it cannot settle early).
    let mut short = vec![0_usize; terms.variants];
    let mut dead = vec![false; terms.variants];
    let mut capped = vec![false; terms.variants];
    for term in &terms.terms {
        if term.floor > 0 {
            short[term.variant] += 1;
        }
        capped[term.variant] |= term.ceiling.is_some();
    }
    let settled_pass = |short: &[usize], dead: &[bool]| {
        (0..terms.variants).any(|v| short[v] == 0 && !dead[v] && !capped[v])
    };
    if !signal_ceilings && settled_pass(&short, &dead) {
        return true;
    }

    let mut per_signal = vec![0_u32; cfg.signals.len()];
    let mut counts = vec![0_u32; terms.len()];
    let crossed = with_rgba(img, |rgba| {
        let pixels = Pixels::new(rgba);
        let scan = pixels.scan(|x, y, rgb| {
            let [r, g, b] = rgb;
            if cfg.is_excluded(r, g, b) {
                return ControlFlow::Continue(());
            }
            let mut hits = 0_u64;
            let signals = per_signal.iter_mut().zip(&cfg.signals).zip(&ceilings);
            for (i, ((count, signal), ceiling)) in signals.enumerate() {
                if !pixels.hits(signal, x, y, rgb) {
                    continue;
                }
                *count += 1;
                if ceiling.is_some_and(|c| *count > c) {
                    return ControlFlow::Break(true);
                }
                hits |= Terms::bit(i);
            }
            if hits == 0 {
                return ControlFlow::Continue(());
            }
            let mut changed = false;
            for (term, count) in terms.terms.iter().zip(counts.iter_mut()) {
                if hits & term.mask == 0 {
                    continue;
                }
                *count += 1;
                if *count == term.floor {
                    short[term.variant] -= 1;
                    changed = true;
                }
                if term.ceiling.is_some_and(|c| *count > c) && !dead[term.variant] {
                    dead[term.variant] = true;
                    changed = true;
                }
            }
            if changed {
                if dead.iter().all(|d| *d) {
                    return ControlFlow::Break(true);
                }
                // Counts only grow: a met, uncapped variant stays met.
                if !signal_ceilings && settled_pass(&short, &dead) {
                    return ControlFlow::Break(false);
                }
            }
            ControlFlow::Continue(())
        });
        matches!(scan, ControlFlow::Break(true))
    });
    !crossed && (0..terms.variants).any(|v| short[v] == 0 && !dead[v])
}
