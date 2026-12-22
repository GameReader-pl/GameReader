//! Speaker-label colour rule: removes detected lines drawn in a name colour,
//! and optionally cuts a differently coloured name off the start of a line,
//! before either costs a recognizer pass.
//!
//! Detection runs on the *preprocessed* image, which grayscale or threshold
//! steps have already stripped of colour, so every decision here reads the
//! **raw** capture. Box coordinates come back in preprocessed space and are
//! scaled onto the raw crop; that is exact for every step except `rotate`,
//! which `RoiPreset::validate` refuses to combine with this rule.

use gr_core::SpeakerLineColor;
use image::{DynamicImage, RgbaImage};

use crate::engine::DetectedCrop;
use crate::line_pixels::{border_median, is_ink, matches_any, Region};

/// What the colour rule did to one frame's crops.
#[derive(Debug, Default)]
pub struct ColorSplit {
    /// Crops that are still dialogue (possibly with a name trimmed off).
    pub kept: Vec<DetectedCrop>,
    /// Crops removed as speaker labels, in detection order.
    pub dropped: Vec<DetectedCrop>,
    /// How many kept crops had an inline label trimmed off.
    pub trimmed: usize,
}

/// Applies `rule` to `crops`, whose boxes are in the coordinate space of a
/// `prepared_w × prepared_h` preprocessed image derived from `raw`.
#[must_use]
pub fn split_by_color(
    raw: &DynamicImage,
    prepared_w: u32,
    prepared_h: u32,
    crops: Vec<DetectedCrop>,
    rule: &SpeakerLineColor,
) -> ColorSplit {
    let rgba = crate::line_pixels::as_rgba(raw);
    let rgba = rgba.as_ref();
    let mut split = ColorSplit::default();
    let Some(scale) = crate::line_pixels::raw_scale(rgba, prepared_w, prepared_h) else {
        split.kept = crops;
        return split;
    };
    for mut crop in crops {
        let Some(region) = Region::of(crop.bbox, scale, rgba) else {
            split.kept.push(crop);
            continue;
        };
        let profile = Profile::measure(rgba, region, rule);
        if profile.is_label(rule) {
            split.dropped.push(crop);
            continue;
        }
        if rule.trim_inline_labels {
            if let Some(cut) = profile.leading_label_cut() {
                if trim_left(&mut crop, f64::from(cut) / f64::from(region.width())) {
                    split.trimmed += 1;
                }
            }
        }
        split.kept.push(crop);
    }
    split
}

/// Pixel counts for one line box: totals for the line verdict, per-column
/// counts for the inline trim.
#[derive(Debug)]
struct Profile {
    area: u64,
    height: u32,
    keep_px: u64,
    drop_px: u64,
    /// Ink that is neither a keep nor a drop colour.
    other_ink_px: u64,
    has_keep: bool,
    /// Per column: pixels that read as dialogue.
    dialogue_cols: Vec<u32>,
    /// Per column: pixels that read as label.
    label_cols: Vec<u32>,
}

impl Profile {
    fn measure(img: &RgbaImage, region: Region, rule: &SpeakerLineColor) -> Self {
        let background = border_median(img, region);
        let width = region.width() as usize;
        let has_keep = !rule.keep.is_empty();
        let has_drop = !rule.drop.is_empty();
        let mut profile = Self {
            area: region.area(),
            height: region.height(),
            keep_px: 0,
            drop_px: 0,
            other_ink_px: 0,
            has_keep,
            dialogue_cols: vec![0; width],
            label_cols: vec![0; width],
        };
        for y in region.y0..region.y1 {
            for x in region.x0..region.x1 {
                let [r, g, b, _] = img.get_pixel(x, y).0;
                let keep = matches_any(&rule.keep, r, g, b);
                let drop = matches_any(&rule.drop, r, g, b);
                let ink = is_ink([r, g, b], background);
                let col = (x - region.x0) as usize;
                if keep {
                    profile.keep_px += 1;
                } else if drop {
                    profile.drop_px += 1;
                } else if ink {
                    profile.other_ink_px += 1;
                }
                // Keep colours define dialogue when given; otherwise any ink
                // that is not a label colour is dialogue.
                let dialogue = if has_keep { keep } else { ink && !drop };
                let label = if has_drop { drop } else { ink && !keep };
                if dialogue {
                    profile.dialogue_cols[col] += 1;
                } else if label {
                    profile.label_cols[col] += 1;
                }
            }
        }
        profile
    }

    /// Whether the whole line is a speaker label.
    fn is_label(&self, rule: &SpeakerLineColor) -> bool {
        let needed = f64::from(rule.min_ratio) * self.area as f64;
        if self.has_keep && (self.keep_px as f64) < needed {
            return true;
        }
        let dialogue = if self.has_keep {
            self.keep_px
        } else {
            self.other_ink_px
        };
        !rule.drop.is_empty() && self.drop_px as f64 >= needed && self.drop_px > dialogue
    }

    /// Column, relative to the box, at which to cut off a leading label, or
    /// `None` when the line does not start with one.
    ///
    /// The label must be at least half a glyph wide (half the line height) and
    /// end before the middle of the line; the cut lands in the gap between the
    /// label's last column and the dialogue's first. Label-coloured columns
    /// right against the first dialogue glyph are its anti-aliased edge, not a
    /// name, and are ignored.
    fn leading_label_cut(&self) -> Option<u32> {
        let min_col = (self.height / 12).max(1);
        let first_dialogue = self.dialogue_cols.iter().position(|&n| n >= min_col)?;
        let guard = (self.height / 6).max(1) as usize;
        let label_end = first_dialogue.saturating_sub(guard);
        let label_cols = &self.label_cols[..label_end];
        let label_width = label_cols.iter().filter(|&&n| n >= min_col).count();
        if label_width == 0
            || (label_width as f64) < f64::from(self.height) * 0.5
            || first_dialogue as f64 > self.dialogue_cols.len() as f64 * 0.6
        {
            return None;
        }
        let last_label = label_cols.iter().rposition(|&n| n >= min_col)?;
        Some(((last_label + 1 + first_dialogue) / 2) as u32)
    }
}

/// Cuts the left `fraction` off a crop's image and box. Returns `false` when
/// the cut would leave nothing (or remove nothing).
fn trim_left(crop: &mut DetectedCrop, fraction: f64) -> bool {
    let (w, h) = (crop.image.width(), crop.image.height());
    let cut = (fraction * f64::from(w)).round() as u32;
    if cut == 0 || cut >= w {
        return false;
    }
    crop.image = crop.image.crop_imm(cut, 0, w - cut, h);
    crop.bbox[0] += fraction * (crop.bbox[2] - crop.bbox[0]);
    true
}

#[cfg(test)]
mod tests;
