//! The original gate: `{ signals, combinator, min_signal_pixels }` with no
//! ratio, ceiling or exclusion. Both combinators share the single-signal
//! path because their floor has exactly the same meaning for one colour.

use gr_core::{SignalCombinator, SubtitleDetectionConfig};
use image::{DynamicImage, RgbaImage};

/// Counts the pixels in `img` matching the configured signals under the
/// combinator. Returns `(matched_pixel_count, total_pixels)`.
///
/// For `Any`, `matched_pixel_count` is the union count. For `All`, it's the
/// smallest per-signal count (the bottleneck signal) — the gate passes iff
/// this is at least `min_signal_pixels`, since every signal must clear that
/// bar independently.
#[must_use]
pub(super) fn count(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> (u32, u32) {
    if cfg.signals.is_empty() {
        // No gates configured: caller treats `None` config as a no-op. We still
        // return the total so the caller can decide.
        let (w, h) = (img.width(), img.height());
        return (0, w.saturating_mul(h));
    }

    // Borrow the RGBA buffer directly when the frame is already `ImageRgba8`
    // (the common case for freshly captured frames); only convert-and-own for
    // other pixel formats.
    let owned_rgba;
    let rgba: &RgbaImage = match img {
        DynamicImage::ImageRgba8(i) => i,
        other => {
            owned_rgba = other.to_rgba8();
            &owned_rgba
        }
    };

    let (w, h) = (rgba.width(), rgba.height());
    let total = w.saturating_mul(h);

    // Iterate the raw RGBA buffer in 4-byte chunks: no per-pixel `Pixel`
    // indexing, and the branch-free `abs_diff` comparisons autovectorize.
    let raw = rgba.as_raw();
    let matched = match cfg.combinator {
        SignalCombinator::Any => match cfg.signals.as_slice() {
            // Single-signal fast path (the common config) — colour + tolerance
            // hoisted out of the loop.
            [signal] => {
                let [sr, sg, sb] = signal.color;
                let t = signal.tolerance;
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| {
                        px[0].abs_diff(sr) <= t
                            && px[1].abs_diff(sg) <= t
                            && px[2].abs_diff(sb) <= t
                    })
                    .count() as u32
            }
            signals => raw
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| signals.iter().any(|s| s.matches_cube(px[0], px[1], px[2])))
                .count() as u32,
        },
        SignalCombinator::All => {
            let mut per_signal = vec![0_u32; cfg.signals.len()];
            for px in raw.as_chunks::<4>().0 {
                for (count, signal) in per_signal.iter_mut().zip(&cfg.signals) {
                    if signal.matches_cube(px[0], px[1], px[2]) {
                        *count += 1;
                    }
                }
            }
            per_signal.into_iter().min().unwrap_or(0)
        }
    };

    (matched, total)
}

/// Counts, for each configured signal in `cfg.signals`, the number of pixels
/// in `img` matching it. Returns one `u32` per signal, in the same order as
/// `cfg.signals`. Empty vec when no signals are configured — the caller treats
/// `None` config as a no-op, so the empty case stays semantically a no-op.
///
/// Combinator-independent: the per-signal pixel count does not depend on
/// `Any`/`All`. The combinator only influences the gate decision (see
/// [`count`] / [`passes`]).
#[must_use]
pub(super) fn count_per_signal(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> Vec<u32> {
    if cfg.signals.is_empty() {
        return Vec::new();
    }

    let owned_rgba;
    let rgba: &RgbaImage = match img {
        DynamicImage::ImageRgba8(i) => i,
        other => {
            owned_rgba = other.to_rgba8();
            &owned_rgba
        }
    };

    let mut per_signal = vec![0_u32; cfg.signals.len()];
    for px in rgba.as_raw().as_chunks::<4>().0 {
        for (count, signal) in per_signal.iter_mut().zip(&cfg.signals) {
            if signal.matches_cube(px[0], px[1], px[2]) {
                *count += 1;
            }
        }
    }
    per_signal
}

/// Gate verdict only, short-circuiting once the floor is cleared.
///
/// This is the hot path: it runs on every ROI on every capture tick, and on a
/// frame that *does* carry a subtitle the answer is usually settled within the
/// first few text rows — yet [`count`] always walks the entire ROI (~600k
/// pixels for a 1920×324 region) to produce an exact total nobody on this path
/// reads. Stopping at the floor turns the common "subtitle present" case from a
/// full scan into a partial one.
///
/// The verdict is identical to [`count`]'s by construction: under `Any` the
/// running union count is monotonically increasing, so crossing the floor is
/// final; under `All` the gate needs *every* signal's own count to clear the
/// floor, and each is likewise monotonic, so once all of them have cleared no
/// later pixel can change the answer. A frame that never clears the floor is
/// still a full scan — there is no way to rule out a match early.
#[must_use]
pub(super) fn passes_fast(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> bool {
    // A floor of zero is cleared before looking at a single pixel — including
    // when no signals are configured, which `count` reports as zero matches.
    if cfg.min_signal_pixels == 0 {
        return true;
    }
    if cfg.signals.is_empty() {
        return false;
    }

    let owned_rgba;
    let rgba: &RgbaImage = match img {
        DynamicImage::ImageRgba8(i) => i,
        other => {
            owned_rgba = other.to_rgba8();
            &owned_rgba
        }
    };
    let raw = rgba.as_raw();
    let floor = cfg.min_signal_pixels;

    if let [signal] = cfg.signals.as_slice() {
        let mut matched = 0;
        for &[r, g, b, _] in raw.as_chunks::<4>().0 {
            if signal.matches_cube(r, g, b) {
                matched += 1;
                if matched >= floor {
                    return true;
                }
            }
        }
        return false;
    }

    match cfg.combinator {
        SignalCombinator::Any => {
            let mut matched = 0;
            for &[r, g, b, _] in raw.as_chunks::<4>().0 {
                if cfg.signals.iter().any(|s| s.matches_cube(r, g, b)) {
                    matched += 1;
                    if matched >= floor {
                        return true;
                    }
                }
            }
            false
        }
        SignalCombinator::All => {
            let mut per_signal = vec![0_u32; cfg.signals.len()];
            // Counting down the signals still short of the floor lets the exit
            // test be a single integer compare per matched pixel.
            let mut remaining = per_signal.len();
            for px in raw.as_chunks::<4>().0 {
                for (count, signal) in per_signal.iter_mut().zip(&cfg.signals) {
                    if *count < floor && signal.matches_cube(px[0], px[1], px[2]) {
                        *count += 1;
                        if *count == floor {
                            remaining -= 1;
                            if remaining == 0 {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
    }
}
