//! The gate for configurations that use anything beyond the original shape:
//! `min_ratio`, ceilings, exclusions, R/G/B or HSV tolerances, outlines.
//! Configurations with variants go through `variants.rs` instead.

use std::ops::ControlFlow;

use gr_core::{SignalCombinator, SubtitleDetectionConfig};
use image::DynamicImage;

use super::pixels::Pixels;
use super::rgba::with_rgba;

/// Gate verdict, stopping once it is settled: a crossed ceiling fails at
/// once; without ceilings, reaching the floor passes at once.
pub(super) fn passes_fast(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> bool {
    let total = img.width().saturating_mul(img.height());
    let floor = cfg.floor_pixels(total);
    let ceilings: Vec<Option<u32>> = cfg
        .signals
        .iter()
        .map(|s| SubtitleDetectionConfig::ceiling_pixels(s, total))
        .collect();
    let has_ceiling = ceilings.iter().any(Option::is_some);
    if floor == 0 && !has_ceiling {
        return true;
    }
    if cfg.signals.is_empty() {
        // Nothing can match: only a zero floor passes, and there are no
        // ceilings to cross.
        return floor == 0;
    }

    let mut per_signal = vec![0_u32; cfg.signals.len()];
    let mut union = 0_u32;
    // Signals still short of the floor (for `All`).
    let mut short = if floor == 0 { 0 } else { per_signal.len() };

    let crossed_ceiling = with_rgba(img, |rgba| {
        let pixels = Pixels::new(rgba);
        let scan = pixels.scan(|x, y, rgb| {
            let [r, g, b] = rgb;
            if cfg.is_excluded(r, g, b) {
                return ControlFlow::Continue(());
            }
            let mut any = false;
            for ((count, signal), ceiling) in per_signal.iter_mut().zip(&cfg.signals).zip(&ceilings)
            {
                if !pixels.hits(signal, x, y, rgb) {
                    continue;
                }
                any = true;
                *count += 1;
                if ceiling.is_some_and(|c| *count > c) {
                    return ControlFlow::Break(true);
                }
                if *count == floor {
                    short -= 1;
                }
            }
            if any {
                union += 1;
            }
            // Without ceilings a met floor is final: counts only grow.
            if !has_ceiling && floor_met(cfg.combinator, union, floor, short) {
                return ControlFlow::Break(false);
            }
            ControlFlow::Continue(())
        });
        matches!(scan, ControlFlow::Break(true))
    });
    !crossed_ceiling && floor_met(cfg.combinator, union, floor, short)
}

fn floor_met(combinator: SignalCombinator, union: u32, floor: u32, short: usize) -> bool {
    match combinator {
        SignalCombinator::Any => union >= floor,
        SignalCombinator::All => short == 0,
    }
}
