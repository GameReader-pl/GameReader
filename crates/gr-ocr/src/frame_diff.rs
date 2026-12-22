//! Ink fingerprints — the "is this the same text?" primitive both change-detection
//! gates are built on.
//!
//! The gates that came before this keyed on a 16x16 **block-average luma**
//! thumbnail. That is exactly the statistic a moving game background perturbs: a
//! subtitle held over gameplay shifts far more than the change budget every
//! frame, so the gate missed and the models re-ran for the whole time the text
//! was on screen. The mean luma of a block says almost nothing about whether the
//! *glyphs* in it changed.
//!
//! So instead of averaging, we **binarize and count strokes**. An
//! [`InkProfile`] is where the ink is in a region — a column histogram, a row
//! histogram, and the total — taken at a luma threshold chosen by Otsu's method,
//! with "ink" defined as the *minority* class. Text is a small fraction of a
//! subtitle region's pixels whichever way round the ROI's preprocessing leaves
//! it, so the minority rule is correct for `grayscale` and `grayscale + invert`
//! pipelines alike without having to know which one ran.
//!
//! # Two ways to define ink, because a crop and an ROI are different problems
//!
//! Otsu only describes the *text* when the region is text-dominated. That holds
//! for a detected crop, which is a line of glyphs and the sliver of background
//! around them — so [`anchor_of`] uses it there.
//!
//! It does **not** hold for a whole ROI. Measured over the real frames in
//! `tweaks/`, a subtitle ROI is mostly live rendered scene: broken-sword's is
//! 1343x278 with a continuous luma spread (p10 115 … p90 236), and Otsu splits
//! *that*, marking 27% of the pixels as "ink". The resulting fingerprint tracks
//! the scene rather than the subtitle, so it reports a change on every frame and
//! the gate it feeds can never fire. Safe, but worthless.
//!
//! What is scene-independent over a whole ROI is the subtitle's **colour**.
//! [`signal_anchor_of`] counts only pixels matching the ROI's configured
//! `SubtitleSignal`s, which is the same test the signal-mask gate already
//! applies — so a moving background perturbs it only where the background
//! happens to be subtitle-coloured, and new text anywhere in the ROI still shows
//! up. An ROI with no signal configured therefore gets no whole-ROI fingerprint
//! at all, and its caller falls back to running detection every tick.
//!
//! # Every ambiguity means "changed"
//!
//! Missing a subtitle is unacceptable, and every gate built on this module can
//! only ever *lose a saving* by answering "changed" — so that is what every
//! unclear case answers. A region whose ink/background split is close to 50/50
//! (no meaningful minority class), one with too little ink to discriminate, and
//! any dimension mismatch all yield `None` or `false` rather than a guess. See
//! [`InkAnchor::matches`].

use gr_core::SubtitleDetectionConfig;
use image::{DynamicImage, GenericImageView};

use crate::engine::DetectedCrop;

mod signal_profile;
pub(crate) use signal_profile::SignalProfile;

/// Column/row histogram resolution. 64 buckets over a subtitle line puts a few
/// characters in each, so a changed word moves several buckets rather than
/// hiding inside one.
const BUCKETS: usize = 64;

/// Ink below this is too little to discriminate with: the tolerances below all
/// scale with the total, so a near-empty region would match almost anything.
/// Regions this sparse are reported as "changed" and pay for a real model pass.
const MIN_INK: u32 = 64;

/// A region whose minority class is within this fraction of half the pixels has
/// no meaningful ink/background split — the choice of class could flip between
/// frames on noise alone, which would silently redefine what is being compared.
/// Expressed in 1/1000ths: 450/1000 means "reject a split more even than 45/55".
const AMBIGUOUS_MINORITY_PER_MILLE: u32 = 450;

/// Total-ink tolerance divisor: a match needs the totals within
/// `max(MIN_TOTAL_SLACK, total / TOTAL_TOLERANCE_DIV)`. ~1.5%.
const TOTAL_TOLERANCE_DIV: u32 = 64;
/// Floor for the total-ink tolerance, so tiny anti-aliasing shifts on a small
/// region are not a change.
const MIN_TOTAL_SLACK: u32 = 4;
/// Distribution tolerance divisor: the summed absolute per-bucket difference
/// must stay under `total / DIST_TOLERANCE_DIV`, on both axes. ~3%.
const DIST_TOLERANCE_DIV: u32 = 32;

/// Where the ink is in a region: how much of it falls in each column band, each
/// row band, and in total.
///
/// Two profiles are only comparable when taken at the same threshold over the
/// same dimensions — [`InkAnchor`] carries both so a comparison cannot silently
/// be made against a differently-measured profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InkProfile {
    columns: [u32; BUCKETS],
    rows: [u32; BUCKETS],
    total: u32,
}

/// How a region decides which pixels are ink. See the module docs for why a
/// crop and a whole ROI need different answers.
#[derive(Debug, Clone, PartialEq)]
enum InkRule {
    /// Luma threshold plus polarity, from Otsu. For a **text crop**, where the
    /// glyphs dominate the region.
    Luma { threshold: u8, ink_is_dark: bool },
    /// Subtitle-colour match. For a **whole ROI**, where a luma split would
    /// describe the game scene instead of the subtitle.
    Signal(SubtitleDetectionConfig),
}

impl InkRule {
    #[inline]
    fn is_ink(&self, r: u8, g: u8, b: u8) -> bool {
        match self {
            Self::Luma {
                threshold,
                ink_is_dark,
            } => {
                let luma = luma8(r, g, b);
                if *ink_is_dark {
                    luma <= *threshold
                } else {
                    luma > *threshold
                }
            }
            Self::Signal(cfg) => crate::signal_mask::is_ink(cfg, r, g, b),
        }
    }
}

/// An `InkProfile` together with everything needed to take a comparable one:
/// the rule that defined ink, and the region's dimensions.
#[derive(Debug, Clone, PartialEq)]
pub struct InkAnchor {
    profile: InkProfile,
    rule: InkRule,
    w: u32,
    h: u32,
}

impl InkAnchor {
    /// Total ink pixels in the anchor. Lets the polarity test assert that the
    /// same strokes measure the same either way round.
    #[cfg(test)]
    #[must_use]
    pub fn ink(&self) -> u32 {
        self.profile.total
    }

    /// Total ink pixels. Diagnostics (`ink_probe`) and tests.
    #[doc(hidden)]
    #[must_use]
    pub fn ink_total(&self) -> u32 {
        self.profile.total
    }

    /// How ink was defined, for the `ink_probe` diagnostic.
    #[doc(hidden)]
    #[must_use]
    pub fn rule_for_debug(&self) -> String {
        match &self.rule {
            InkRule::Luma {
                threshold,
                ink_is_dark,
            } => format!("luma>{threshold} dark={ink_is_dark}"),
            InkRule::Signal(cfg) => format!("signal x{}", cfg.signals.len()),
        }
    }

    /// Does `img` still carry the same ink as this anchor?
    ///
    /// Measured with the anchor's **own** rule. Re-deriving the rule from the new
    /// frame would let a background change move the threshold and silently
    /// redefine what counts as ink, which is precisely how the mean-luma gate
    /// this replaced failed. Any dimension mismatch, or any tolerance exceeded,
    /// is `false`.
    #[must_use]
    pub fn matches(&self, img: &DynamicImage) -> bool {
        matches!(self.compare(img), HoldMatch::Same)
    }

    /// [`Self::matches`] with the reason attached, so a gate that never fires can
    /// say *why* instead of leaving the operator to guess. Tuning this without
    /// the numbers is how the first two attempts at these tolerances went wrong.
    #[must_use]
    pub fn compare(&self, img: &DynamicImage) -> HoldMatch {
        let (w, h) = (img.width(), img.height());
        if w != self.w || h != self.h {
            return HoldMatch::Resized {
                was: (self.w, self.h),
                now: (w, h),
            };
        }
        let now = match &self.rule {
            InkRule::Signal(cfg) => signal_profile::measure(img, cfg),
            rule => profile_at(img, rule, Region::whole(w, h)),
        };
        self.compare_profile(&now)
    }

    fn compare_profile(&self, now: &InkProfile) -> HoldMatch {
        if self.profile.total < MIN_INK || now.total < MIN_INK {
            return HoldMatch::Sparse {
                anchor_ink: self.profile.total,
                now_ink: now.total,
            };
        }
        let report = HoldDistance {
            anchor_ink: self.profile.total,
            now_ink: now.total,
            d_total: self.profile.total.abs_diff(now.total),
            total_budget: (self.profile.total / TOTAL_TOLERANCE_DIV).max(MIN_TOTAL_SLACK),
            d_columns: distance(&self.profile.columns, &now.columns),
            d_rows: distance(&self.profile.rows, &now.rows),
            dist_budget: self.profile.total / DIST_TOLERANCE_DIV,
        };
        if report.d_total <= report.total_budget
            && report.d_columns <= report.dist_budget
            && report.d_rows <= report.dist_budget
        {
            HoldMatch::Same
        } else {
            HoldMatch::Moved(report)
        }
    }
}

/// Why a hold did or did not match. Carried so the gate can report a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldMatch {
    /// Same ink: the caller may hold.
    Same,
    /// The ROI changed size between ticks, so the two are not comparable.
    Resized { was: (u32, u32), now: (u32, u32) },
    /// Too little ink on one side for the proportional tolerances to mean
    /// anything.
    Sparse { anchor_ink: u32, now_ink: u32 },
    /// Comparable, but outside tolerance.
    Moved(HoldDistance),
}

/// How far a frame sits from an anchor, beside the budgets it had to stay
/// inside. Logged on a miss so the tolerances can be set from measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldDistance {
    pub anchor_ink: u32,
    pub now_ink: u32,
    pub d_total: u32,
    pub total_budget: u32,
    pub d_columns: u32,
    pub d_rows: u32,
    pub dist_budget: u32,
}

impl InkProfile {
    /// Tolerance comparison. `self` is the reference (its total sets the
    /// budgets); see the `*_TOLERANCE_DIV` constants.
    #[must_use]
    fn matches(&self, other: &InkProfile) -> bool {
        if self.total < MIN_INK || other.total < MIN_INK {
            return false;
        }
        let slack = (self.total / TOTAL_TOLERANCE_DIV).max(MIN_TOTAL_SLACK);
        if self.total.abs_diff(other.total) > slack {
            return false;
        }
        let budget = self.total / DIST_TOLERANCE_DIV;
        distance(&self.columns, &other.columns) <= budget
            && distance(&self.rows, &other.rows) <= budget
    }
}

/// Summed absolute per-bucket difference.
fn distance(a: &[u32; BUCKETS], b: &[u32; BUCKETS]) -> u32 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| x.abs_diff(*y))
        .sum::<u32>()
}

/// A rectangle to fingerprint, in pixel coordinates, already clamped to the
/// image.
#[derive(Debug, Clone, Copy)]
struct Region {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Region {
    fn whole(w: u32, h: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }

    fn width(self) -> u32 {
        self.x1 - self.x0
    }

    fn height(self) -> u32 {
        self.y1 - self.y0
    }
}

/// Otsu-based anchor for a **text crop**, or `None` when the region has no
/// usable ink/background split (see the module docs — `None` means "treat as
/// changed").
///
/// Do not use this on a whole ROI: over live game scene, Otsu describes the
/// scene rather than the subtitle. [`signal_anchor_of`] is the whole-ROI answer.
#[must_use]
pub fn anchor_of(img: &DynamicImage) -> Option<InkAnchor> {
    let (w, h) = (img.width(), img.height());
    let region = Region::whole(w, h);
    if region.width() == 0 || region.height() == 0 {
        return None;
    }
    let histogram = histogram(img, region);
    let total_px: u32 = histogram.iter().sum();
    if total_px == 0 {
        return None;
    }
    let threshold = otsu(&histogram, total_px)?;

    // Both class counts fall straight out of the histogram, so picking the
    // minority costs nothing beyond a prefix sum.
    let dark: u32 = histogram[..=threshold as usize].iter().sum();
    let light = total_px - dark;
    let minority = dark.min(light);
    // Reject a split too close to even to have a stable minority.
    if u64::from(minority) * 1000 >= u64::from(total_px) * u64::from(AMBIGUOUS_MINORITY_PER_MILLE) {
        return None;
    }
    let rule = InkRule::Luma {
        threshold,
        ink_is_dark: dark <= light,
    };
    finish(img, region, rule)
}

/// Subtitle-colour anchor for a **whole ROI**, taken on the *raw* crop — the
/// signals are RGB, so this must run before any grayscale preprocessing.
///
/// `None` when there are no signals configured, or when too few pixels match to
/// discriminate with. Both mean "no hold is possible here", which the caller
/// turns into "run detection", so an ROI without a signal config simply keeps
/// paying for detection on every tick.
#[must_use]
pub fn signal_anchor_of(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> Option<InkAnchor> {
    SignalProfile::new(img, cfg)?.into_anchor()
}

/// Profile the region under the Otsu rule, rejecting a fingerprint too
/// sparse for the proportional tolerances to mean anything.
fn finish(img: &DynamicImage, region: Region, rule: InkRule) -> Option<InkAnchor> {
    let profile = profile_at(img, &rule, region);
    if profile.total < MIN_INK {
        return None;
    }
    Some(InkAnchor {
        profile,
        rule,
        w: region.width(),
        h: region.height(),
    })
}

/// 256-bin luma histogram over `region`.
fn histogram(img: &DynamicImage, region: Region) -> [u32; 256] {
    let mut bins = [0u32; 256];
    for_each_pixel(img, region, |_x, _y, r, g, b| {
        bins[luma8(r, g, b) as usize] += 1;
    });
    bins
}

/// Otsu's threshold from a histogram: the split maximizing between-class
/// variance. `None` when every pixel is the same value (no split exists).
///
/// **The midpoint of the tied plateau, not its first value.** A subtitle region
/// is strongly bimodal, so every threshold between the two clusters partitions
/// the pixels identically and scores identically. Taking the first such value
/// leaves the threshold flush against the top of the background cluster, where
/// any brightening of the scene crosses it and reads as a flood of new ink —
/// which would make the hold gate fire only over a perfectly still background.
/// Centring it in the empty gap is what buys the tolerance to a moving one.
fn otsu(histogram: &[u32; 256], total: u32) -> Option<u8> {
    let sum: u64 = histogram
        .iter()
        .enumerate()
        .map(|(v, n)| v as u64 * u64::from(*n))
        .sum();
    let mut weight_below: u64 = 0;
    let mut sum_below: u64 = 0;
    let mut best_variance = 0.0_f64;
    let mut first_best: Option<usize> = None;
    let mut last_best: usize = 0;
    for (value, count) in histogram.iter().enumerate() {
        weight_below += u64::from(*count);
        if weight_below == 0 {
            continue;
        }
        let weight_above = u64::from(total) - weight_below;
        if weight_above == 0 {
            break;
        }
        sum_below += value as u64 * u64::from(*count);
        let mean_below = sum_below as f64 / weight_below as f64;
        let mean_above = (sum - sum_below) as f64 / weight_above as f64;
        let delta = mean_below - mean_above;
        let variance = weight_below as f64 * weight_above as f64 * delta * delta;
        if variance > best_variance {
            best_variance = variance;
            first_best = Some(value);
            last_best = value;
        } else if first_best.is_some() && variance == best_variance {
            // An empty bin between the clusters: same partition, same score.
            last_best = value;
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    first_best.map(|first| ((first + last_best) / 2) as u8)
}

/// Count ink into column/row buckets under a fixed rule.
fn profile_at(img: &DynamicImage, rule: &InkRule, region: Region) -> InkProfile {
    profile_matching(img, region, |r, g, b| rule.is_ink(r, g, b))
}

fn profile_matching(
    img: &DynamicImage,
    region: Region,
    is_ink: impl Fn(u8, u8, u8) -> bool,
) -> InkProfile {
    let (rw, rh) = (region.width().max(1), region.height().max(1));
    let mut columns = [0u32; BUCKETS];
    let mut rows = [0u32; BUCKETS];
    let mut total = 0u32;
    #[allow(clippy::cast_possible_truncation)]
    let buckets = BUCKETS as u32;
    for_each_pixel(img, region, |x, y, r, g, b| {
        if !is_ink(r, g, b) {
            return;
        }
        let cx = ((x - region.x0) * buckets / rw).min(buckets - 1) as usize;
        let cy = ((y - region.y0) * buckets / rh).min(buckets - 1) as usize;
        columns[cx] += 1;
        rows[cy] += 1;
        total += 1;
    });
    InkProfile {
        columns,
        rows,
        total,
    }
}

/// Walk `region`, calling `f(x, y, r, g, b)` per pixel. A luma source reports
/// its value in all three channels, so a colour rule sees grey and a luma rule
/// is unaffected.
///
/// Raw crops arrive as `Rgba8` and detected crops as `Rgb8`; the prepared image
/// is `ImageLuma8` (every shipped ROI pipeline starts with `Grayscale`), so
/// those three get raw-slice fast paths. `DynamicImage::get_pixel` on the general
/// arm is a ten-arm enum match plus a bounds-checked index plus a conversion,
/// none of which the optimizer can hoist out of a per-pixel loop.
fn for_each_pixel<F: FnMut(u32, u32, u8, u8, u8)>(img: &DynamicImage, region: Region, mut f: F) {
    match img {
        DynamicImage::ImageLuma8(luma) => raw_walk(luma.as_raw(), luma.width(), 1, region, f),
        DynamicImage::ImageRgb8(rgb) => raw_walk(rgb.as_raw(), rgb.width(), 3, region, f),
        DynamicImage::ImageRgba8(rgba) => raw_walk(rgba.as_raw(), rgba.width(), 4, region, f),
        other => {
            for y in region.y0..region.y1 {
                for x in region.x0..region.x1 {
                    let px = other.get_pixel(x, y);
                    f(x, y, px[0], px[1], px[2]);
                }
            }
        }
    }
}

/// Raw-buffer walk shared by the Luma8/Rgb8/Rgba8 paths. `bpp` is 1 for luma
/// (broadcast to all three channels), 3 for RGB, 4 for RGBA (alpha is never
/// read).
fn raw_walk<F: FnMut(u32, u32, u8, u8, u8)>(
    raw: &[u8],
    img_w: u32,
    bpp: usize,
    region: Region,
    mut f: F,
) {
    let stride = img_w as usize * bpp;
    for y in region.y0..region.y1 {
        let row_start = y as usize * stride;
        for x in region.x0..region.x1 {
            let px = row_start + x as usize * bpp;
            let Some(chunk) = raw.get(px..px + bpp) else {
                continue;
            };
            if bpp == 1 {
                f(x, y, chunk[0], chunk[0], chunk[0]);
            } else {
                f(x, y, chunk[0], chunk[1], chunk[2]);
            }
        }
    }
}

/// sRGB luma in fixed point (`[2126, 7152, 722] / 10000`).
///
/// Truncating in integer arithmetic keeps this branch-free and independent of
/// `image`'s float conversion. A profile is only ever compared against another
/// taken through this same function, so the one-off rounding difference from
/// `to_luma8` cannot matter.
#[inline]
#[must_use]
fn luma8(r: u8, g: u8, b: u8) -> u8 {
    let y = u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722;
    #[allow(clippy::cast_possible_truncation)]
    {
        (y / 10_000) as u8
    }
}

/// Diagnostics for the `crop_probe` example: `(total_ink, 0, 0)` for `img`.
#[doc(hidden)]
#[must_use]
pub fn profile_stats(img: &DynamicImage) -> Option<(u32, u32, u32)> {
    anchor_of(img).map(|a| (a.profile.total, 0, 0))
}

/// Diagnostics for the `crop_probe` example: how far `other` sits from `base`'s
/// profile, measured under `base`'s rule — `(|d_total|, d_columns, d_rows)`.
#[doc(hidden)]
#[must_use]
pub fn profile_delta(base: &DynamicImage, other: &DynamicImage) -> Option<(u32, u32, u32)> {
    let a = anchor_of(base)?;
    let region = Region::whole(other.width(), other.height());
    let p = profile_at(other, &a.rule, region);
    Some((
        a.profile.total.abs_diff(p.total),
        distance(&a.profile.columns, &p.columns),
        distance(&a.profile.rows, &p.rows),
    ))
}

/// bbox quantization step (pixels) for a [`CropSignature`]. Boxes landing in the
/// same 4px cell are treated as the same position.
const CROP_BBOX_QUANT: f64 = 4.0;

/// A per-ROI fingerprint of the detector's output for one frame: for every
/// detected crop, its bounding box quantized to [`CROP_BBOX_QUANT`] pixels plus
/// an [`InkAnchor`] over the crop image. Comparing signatures across frames lets
/// the pipeline skip *recognition* while the same subtitle persists over a
/// moving background.
///
/// The anchor is `Option` because a crop with no usable ink split reports as
/// changed (see the module docs) — the entry is kept so the crop *count* still
/// participates in the comparison.
pub type CropSignature = Vec<([i64; 4], Option<InkAnchor>)>;

/// Build a [`CropSignature`] from the detector's crops.
#[must_use]
pub fn crop_signature(crops: &[DetectedCrop]) -> CropSignature {
    crops
        .iter()
        .map(|c| {
            let q = [
                (c.bbox[0] / CROP_BBOX_QUANT).round() as i64,
                (c.bbox[1] / CROP_BBOX_QUANT).round() as i64,
                (c.bbox[2] / CROP_BBOX_QUANT).round() as i64,
                (c.bbox[3] / CROP_BBOX_QUANT).round() as i64,
            ];
            (q, anchor_of(&c.image))
        })
        .collect()
}

/// Returns `true` when two signatures describe the same on-screen text: same
/// crop count, every box within one quant cell, and every crop's ink unchanged.
///
/// An entry whose anchor is `None` on either side fails the comparison — an
/// unmeasurable crop is never assumed unchanged.
#[must_use]
pub fn crop_signatures_match(prev: &CropSignature, curr: &CropSignature) -> bool {
    if prev.len() != curr.len() || prev.is_empty() {
        return false;
    }
    prev.iter().zip(curr.iter()).all(|((pb, pa), (cb, ca))| {
        if !pb.iter().zip(cb.iter()).all(|(a, b)| (a - b).abs() <= 1) {
            return false;
        }
        match (pa, ca) {
            (Some(prev), Some(curr)) => prev.profile.matches(&curr.profile),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, Rgba, RgbaImage};

    /// A dark-background region with light "text" strokes: vertical bars at the
    /// given x positions. Close enough to a binarized subtitle line for the
    /// profile math, and exact enough to reason about.
    fn text_frame(w: u32, h: u32, bars: &[u32]) -> DynamicImage {
        let mut img = GrayImage::from_pixel(w, h, Luma([20]));
        for &x in bars {
            for dx in 0..6 {
                for y in h / 4..(h * 3 / 4) {
                    if x + dx < w {
                        img.put_pixel(x + dx, y, Luma([235]));
                    }
                }
            }
        }
        DynamicImage::ImageLuma8(img)
    }

    /// Deterministic pseudo-random background noise painted only where there is
    /// no text — a moving game scene behind a static subtitle.
    fn with_moving_background(base: &DynamicImage, seed: u64) -> DynamicImage {
        let mut img = base.to_luma8();
        let mut state = seed | 1;
        for px in img.pixels_mut() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            if px.0[0] < 128 {
                // Background only: vary it wildly, but keep it on the dark side
                // of any sane threshold, exactly as a real scene's mid-tones
                // sit below bright subtitle glyphs.
                px.0[0] = (state >> 33) as u8 % 110;
            }
        }
        DynamicImage::ImageLuma8(img)
    }

    fn bars() -> Vec<u32> {
        (0..12).map(|i| 20 + i * 30).collect()
    }

    #[test]
    fn identical_frames_match() {
        let frame = text_frame(400, 80, &bars());
        let anchor = anchor_of(&frame).expect("a text frame has an ink split");
        assert!(anchor.matches(&frame));
    }

    /// The regression this module exists for. The old 16x16 block-average luma
    /// thumbnail failed here — a moving background shifted far more than its
    /// 3-cell budget every frame, so a held subtitle re-ran both models for as
    /// long as it was on screen.
    #[test]
    fn the_same_text_over_a_moving_background_is_still_a_match() {
        let frame = text_frame(400, 80, &bars());
        let anchor = anchor_of(&frame).expect("a text frame has an ink split");
        for seed in 1..8_u64 {
            let moved = with_moving_background(&frame, seed * 7919);
            assert!(
                anchor.matches(&moved),
                "background variation {seed} read as a text change"
            );
        }
    }

    /// The no-miss property: a word added to the *same* line must break the
    /// match, or the pipeline would hold a stale reading.
    #[test]
    fn adding_text_to_the_line_is_a_change() {
        let frame = text_frame(400, 80, &bars());
        let anchor = anchor_of(&frame).expect("ink split");
        let mut more = bars();
        more.extend([380, 386]);
        assert!(!anchor.matches(&text_frame(400, 80, &more)));
    }

    /// The no-miss property that a box-only gate could not have: a second
    /// speaker's line appearing *elsewhere in the ROI*, away from the text that
    /// was already there, must break the match.
    #[test]
    fn a_second_line_elsewhere_in_the_roi_is_a_change() {
        // Text only in the lower half of a tall ROI...
        let mut base = GrayImage::from_pixel(400, 160, Luma([20]));
        for &x in &bars() {
            for dx in 0..6 {
                for y in 100..140 {
                    base.put_pixel(x + dx, y, Luma([235]));
                }
            }
        }
        let frame = DynamicImage::ImageLuma8(base.clone());
        let anchor = anchor_of(&frame).expect("ink split");
        assert!(anchor.matches(&frame));

        // ...and now a new line appears in the upper half.
        let mut second = base;
        for &x in &bars() {
            for dx in 0..6 {
                for y in 20..60 {
                    second.put_pixel(x + dx, y, Luma([235]));
                }
            }
        }
        assert!(
            !anchor.matches(&DynamicImage::ImageLuma8(second)),
            "a new line above the held one must never read as unchanged"
        );
    }

    /// Same ink total, moved: the row/column histograms are what catch this.
    /// Without them a re-laid-out line of identical length would read unchanged.
    #[test]
    fn the_same_amount_of_ink_in_a_different_place_is_a_change() {
        let frame = text_frame(400, 80, &bars());
        let anchor = anchor_of(&frame).expect("ink split");
        let shifted: Vec<u32> = bars().iter().map(|x| x + 10).collect();
        assert!(!anchor.matches(&text_frame(400, 80, &shifted)));
    }

    /// Text renders dark-on-light after a `grayscale + invert` ROI pipeline, so
    /// the minority rule has to work either way round.
    #[test]
    fn both_ink_polarities_work() {
        let normal = text_frame(400, 80, &bars());
        let inverted = {
            let mut img = normal.to_luma8();
            for px in img.pixels_mut() {
                px.0[0] = 255 - px.0[0];
            }
            DynamicImage::ImageLuma8(img)
        };
        let a = anchor_of(&normal).expect("ink split");
        let b = anchor_of(&inverted).expect("ink split");
        assert_ne!(
            a.rule_for_debug(),
            b.rule_for_debug(),
            "polarity should flip"
        );
        assert_eq!(a.ink(), b.ink(), "the same strokes are the same ink");
        assert!(b.matches(&inverted));
    }

    #[test]
    fn a_uniform_region_has_no_ink_split() {
        let flat = DynamicImage::ImageLuma8(GrayImage::from_pixel(64, 64, Luma([128])));
        assert!(anchor_of(&flat).is_none());
    }

    /// An even split has no stable minority class — the choice could flip on
    /// noise, silently changing what is being compared, so it must be refused.
    #[test]
    fn an_even_split_is_refused_rather_than_guessed() {
        let mut img = GrayImage::new(64, 64);
        for (i, px) in img.pixels_mut().enumerate() {
            px.0[0] = if i % 2 == 0 { 10 } else { 245 };
        }
        assert!(anchor_of(&DynamicImage::ImageLuma8(img)).is_none());
    }

    #[test]
    fn a_region_with_too_little_ink_is_refused() {
        // Four ink pixels in a large field: every tolerance would be degenerate.
        let mut img = GrayImage::from_pixel(200, 200, Luma([20]));
        for x in 0..4 {
            img.put_pixel(x, 0, Luma([250]));
        }
        assert!(anchor_of(&DynamicImage::ImageLuma8(img)).is_none());
    }

    #[test]
    fn differing_dimensions_never_match() {
        let anchor = anchor_of(&text_frame(400, 80, &bars())).expect("ink split");
        assert!(!anchor.matches(&text_frame(420, 80, &bars())));
    }

    #[test]
    fn colour_sources_take_the_same_measurement_as_grayscale() {
        let luma = text_frame(400, 80, &bars());
        let rgba = {
            let src = luma.to_luma8();
            let mut out = RgbaImage::new(src.width(), src.height());
            for (x, y, px) in src.enumerate_pixels() {
                let v = px.0[0];
                out.put_pixel(x, y, Rgba([v, v, v, 255]));
            }
            DynamicImage::ImageRgba8(out)
        };
        let anchor = anchor_of(&luma).expect("ink split");
        assert!(anchor.matches(&rgba));
    }

    #[test]
    fn crop_signatures_need_the_same_count_and_places() {
        let crop = |bbox: [f64; 4]| DetectedCrop {
            image: text_frame(200, 48, &[10, 40, 70, 100, 130, 160]),
            bbox,
        };
        let a = crop_signature(&[crop([0.0, 0.0, 200.0, 48.0])]);
        let b = crop_signature(&[crop([0.0, 0.0, 200.0, 48.0])]);
        assert!(crop_signatures_match(&a, &b));

        // Moved box ⇒ change.
        let moved = crop_signature(&[crop([0.0, 40.0, 200.0, 88.0])]);
        assert!(!crop_signatures_match(&a, &moved));

        // Extra line ⇒ change.
        let two = crop_signature(&[
            crop([0.0, 0.0, 200.0, 48.0]),
            crop([0.0, 50.0, 200.0, 98.0]),
        ]);
        assert!(!crop_signatures_match(&a, &two));

        // Empty ⇒ never a match (nothing to hold on to).
        let empty: CropSignature = Vec::new();
        assert!(!crop_signatures_match(&empty, &empty));
    }

    #[test]
    fn an_unmeasurable_crop_is_never_assumed_unchanged() {
        let flat = DetectedCrop {
            image: DynamicImage::ImageLuma8(GrayImage::from_pixel(64, 32, Luma([128]))),
            bbox: [0.0, 0.0, 64.0, 32.0],
        };
        let sig = crop_signature(&[flat]);
        assert!(sig[0].1.is_none(), "a flat crop has no ink split");
        assert!(!crop_signatures_match(&sig, &sig.clone()));
    }
}
