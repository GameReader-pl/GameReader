//! Line-appearance check ([`gr_core::LineAppearance`]): drops detected lines
//! that do not look like subtitle text, such as a licence plate inside the
//! ROI, before either costs a recognizer pass.
//!
//! Like [`crate::speaker_color`] it reads the **raw** capture, because
//! preprocessing strips colour, and maps preprocessed boxes back onto it
//! (exact for every step except `rotate`, which `RoiPreset::validate` refuses
//! to combine with this check).
//!
//! Every measurement is relative so one profile holds across resolutions and
//! HDR/SDR captures: ink is what differs from the line's own background, and
//! height is the letters' height (measured on the ink, see `text_height`) as
//! a share of the ROI height.

use gr_core::{LineAppearance, LineInkRule, SubtitleSignal};
use image::{DynamicImage, RgbaImage};
use serde::Serialize;
use specta::Type;

use crate::engine::DetectedCrop;
use crate::line_pixels::{as_rgba, border_median, is_ink, matches_any, raw_scale, Region};

/// RGB box tolerance used when measuring a line's dominant ink colour; the
/// editor uses the same value when it turns a measurement into a rule, so the
/// reported share is what that rule would see.
pub const LEARN_INK_TOLERANCE: u8 = 48;

/// Share of a line's non-ink pixels that must match a subtitle box colour.
///
/// The background condition asks whether the text sits on the subtitle box,
/// so it looks between the glyphs instead of at one colour from the box's
/// edge: a detector box pads its text, and when the text sits near the edge
/// of a tight box that padding lands on the scene. The strip of scene stays a
/// minority of the non-ink pixels, while text drawn straight on the scene
/// (a licence plate, a sign) has almost none on the box colour.
const BACKGROUND_MIN_SHARE: f64 = 0.5;

/// Which condition of [`LineAppearance`] a line failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMiss {
    /// Too little of its ink is drawn in a subtitle text colour.
    Ink,
    /// Its background matches no subtitle box colour.
    Background,
    /// Its height lies outside the accepted range.
    Height,
}

/// What a line looks like on the raw capture, reported to the preset editor
/// so an author can turn a correct line into a [`LineAppearance`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Type)]
pub struct LineMeasurement {
    /// Average colour of the most common ink colour.
    pub ink_color: [u8; 3],
    /// Share of the line's ink within [`LEARN_INK_TOLERANCE`] of `ink_color`.
    pub ink_share: f32,
    /// Per-channel median of the box's non-ink pixels: the colour the text
    /// sits on, read between the glyphs rather than on the box's edge.
    pub background: [u8; 3],
    /// Letter height as a share of the ROI height: the dense band of the
    /// line's ink rows, not the detector box, which pads, tilts and clamps.
    pub height_ratio: f32,
}

/// What the check did to one frame's crops.
#[derive(Debug, Default)]
pub struct AppearanceSplit {
    /// Crops that look like subtitles.
    pub kept: Vec<DetectedCrop>,
    /// Crops removed, in detection order, with the first failed condition.
    pub dropped: Vec<(DetectedCrop, AppearanceMiss)>,
}

/// Applies `rule` to `crops`, whose boxes are in the coordinate space of a
/// `prepared_w × prepared_h` preprocessed image derived from `raw` (the ROI
/// crop of the capture).
#[must_use]
pub fn split_by_appearance(
    raw: &DynamicImage,
    prepared_w: u32,
    prepared_h: u32,
    crops: Vec<DetectedCrop>,
    rule: &LineAppearance,
) -> AppearanceSplit {
    let rgba = as_rgba(raw);
    let rgba = rgba.as_ref();
    let mut split = AppearanceSplit::default();
    let Some(scale) = raw_scale(rgba, prepared_w, prepared_h) else {
        split.kept = crops;
        return split;
    };
    for crop in crops {
        let miss = Region::of(crop.bbox, scale, rgba).and_then(|r| evaluate(rgba, r, rule));
        match miss {
            Some(miss) => split.dropped.push((crop, miss)),
            None => split.kept.push(crop),
        }
    }
    split
}

/// One line box as the preset editor sees it: what it looks like, and which
/// condition of the ROI's check (if any) it fails.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Type)]
pub struct LineInspection {
    /// `None` where the box does not map onto the raw capture.
    pub measurement: Option<LineMeasurement>,
    /// The first failed condition; `None` when the line passes or no check
    /// is active.
    pub miss: Option<AppearanceMiss>,
}

/// Inspects each box (preprocessed coordinates, like detection's) on `raw`,
/// in order. `rule` is evaluated when given and active; measurements are
/// always taken. For the editor only — the live path uses
/// [`split_by_appearance`], which skips the measurement pass.
#[must_use]
pub fn inspect_boxes(
    raw: &DynamicImage,
    prepared_w: u32,
    prepared_h: u32,
    boxes: &[[f64; 4]],
    rule: Option<&LineAppearance>,
) -> Vec<LineInspection> {
    let rgba = as_rgba(raw);
    let rgba = rgba.as_ref();
    let rule = rule.filter(|rule| rule.is_active());
    let Some(scale) = raw_scale(rgba, prepared_w, prepared_h) else {
        let empty = LineInspection {
            measurement: None,
            miss: None,
        };
        return vec![empty; boxes.len()];
    };
    boxes
        .iter()
        .map(|&bbox| {
            let region = Region::of(bbox, scale, rgba);
            LineInspection {
                measurement: region.map(|r| measure(rgba, r)),
                miss: region
                    .zip(rule)
                    .and_then(|(r, rule)| evaluate(rgba, r, rule)),
            }
        })
        .collect()
}

/// The first condition `region` fails, or `None` when it looks like a
/// subtitle. Cheapest conditions first.
fn evaluate(img: &RgbaImage, region: Region, rule: &LineAppearance) -> Option<AppearanceMiss> {
    let background = border_median(img, region);
    if let Some(range) = rule.height {
        let ratio = height_ratio(img, region, background);
        if ratio < range.min_ratio || ratio > range.max_ratio {
            return Some(AppearanceMiss::Height);
        }
    }
    if let Some(bg_rule) = rule.active_background() {
        if !sits_on(img, region, background, &bg_rule.colors) {
            return Some(AppearanceMiss::Background);
        }
    }
    if let Some(ink_rule) = rule.active_ink() {
        if !ink_matches(img, region, background, ink_rule) {
            return Some(AppearanceMiss::Ink);
        }
    }
    None
}

/// Letter height (see [`text_height`]) as a share of the ROI height.
fn height_ratio(img: &RgbaImage, region: Region, background: [u8; 3]) -> f32 {
    let height = text_height::text_height(img, region, background);
    (f64::from(height) / f64::from(img.height())) as f32
}

/// Whether at least [`BACKGROUND_MIN_SHARE`] of the box's non-ink pixels
/// match one of `colors`. `background` is the edge estimate that tells ink
/// from the rest; a pixel matching `colors` always counts as non-ink.
fn sits_on(
    img: &RgbaImage,
    region: Region,
    background: [u8; 3],
    colors: &[SubtitleSignal],
) -> bool {
    let mut between = 0u64;
    let mut matched = 0u64;
    for y in region.y0..region.y1 {
        for x in region.x0..region.x1 {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            // A box colour is never ink: when the edge lies on a scene far
            // from it (a red wall), the box itself would otherwise count as
            // glyphs and leave only the scene to vote.
            if matches_any(colors, r, g, b) {
                matched += 1;
                between += 1;
            } else if !is_ink([r, g, b], background) {
                between += 1;
            }
        }
    }
    between > 0 && matched as f64 >= BACKGROUND_MIN_SHARE * between as f64
}

/// Per-channel median of the box's non-ink pixels, or `edge` when every pixel
/// is ink.
fn between_glyphs(img: &RgbaImage, region: Region, edge: [u8; 3]) -> [u8; 3] {
    let mut hist = [[0u32; 256]; 3];
    let mut count = 0u32;
    for y in region.y0..region.y1 {
        for x in region.x0..region.x1 {
            let px = img.get_pixel(x, y).0;
            if is_ink([px[0], px[1], px[2]], edge) {
                continue;
            }
            for (channel, value) in hist.iter_mut().zip(px) {
                channel[usize::from(value)] += 1;
            }
            count += 1;
        }
    }
    if count == 0 {
        return edge;
    }
    let half = count / 2;
    hist.map(|channel| {
        let mut seen = 0;
        channel
            .iter()
            .position(|&n| {
                seen += n;
                seen > half
            })
            .unwrap_or(0) as u8
    })
}

fn ink_matches(img: &RgbaImage, region: Region, background: [u8; 3], rule: &LineInkRule) -> bool {
    let mut ink = 0u64;
    let mut matched = 0u64;
    for y in region.y0..region.y1 {
        for x in region.x0..region.x1 {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            if !is_ink([r, g, b], background) {
                continue;
            }
            ink += 1;
            if matches_any(&rule.colors, r, g, b) {
                matched += 1;
            }
        }
    }
    // A box with no ink carries no text colour to vouch for it.
    ink > 0 && matched as f64 >= f64::from(rule.min_ratio) * ink as f64
}

/// Bins per channel when looking for the dominant ink colour.
const BINS: usize = 16;

fn measure(img: &RgbaImage, region: Region) -> LineMeasurement {
    let background = border_median(img, region);
    let mut counts = vec![0u32; BINS * BINS * BINS];
    let mut sums = vec![[0u64; 3]; BINS * BINS * BINS];
    let mut ink = 0u64;
    for y in region.y0..region.y1 {
        for x in region.x0..region.x1 {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            if !is_ink([r, g, b], background) {
                continue;
            }
            ink += 1;
            let bin = bin_of([r, g, b]);
            counts[bin] += 1;
            for (sum, value) in sums[bin].iter_mut().zip([r, g, b]) {
                *sum += u64::from(value);
            }
        }
    }
    let dominant = counts
        .iter()
        .enumerate()
        .max_by_key(|&(_, &n)| n)
        .map_or(0, |(bin, _)| bin);
    let ink_color = match u64::from(counts[dominant]) {
        0 => background,
        n => sums[dominant].map(|sum| (sum / n) as u8),
    };
    let mut near = 0u64;
    if ink > 0 {
        for y in region.y0..region.y1 {
            for x in region.x0..region.x1 {
                let [r, g, b, _] = img.get_pixel(x, y).0;
                let close = [r, g, b]
                    .iter()
                    .zip(ink_color)
                    .all(|(&c, target)| c.abs_diff(target) <= LEARN_INK_TOLERANCE);
                if close && is_ink([r, g, b], background) {
                    near += 1;
                }
            }
        }
    }
    LineMeasurement {
        ink_color,
        ink_share: if ink == 0 {
            0.0
        } else {
            (near as f64 / ink as f64) as f32
        },
        background: between_glyphs(img, region, background),
        height_ratio: height_ratio(img, region, background),
    }
}

fn bin_of([r, g, b]: [u8; 3]) -> usize {
    let q = |c: u8| usize::from(c) * BINS / 256;
    (q(r) * BINS + q(g)) * BINS + q(b)
}

mod text_height;

#[cfg(test)]
mod tests;
