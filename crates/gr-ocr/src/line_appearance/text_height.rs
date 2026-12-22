//! Letter height of one detected line, read from its ink rather than its box.
//!
//! A detector box is a poor ruler for text size. DB's unclip step pads each
//! box by `area × ratio / perimeter`, so a short word gets a smaller margin
//! than a long sentence in the same font; the box is the axis-aligned bound
//! of a minimum-area rectangle, so a long line fitted 1° off horizontal gains
//! ~10 px of height; and a box that reaches the ROI edge is clamped. Two
//! screenshots with identical letters could therefore land on both sides of
//! a height range.
//!
//! The height is instead measured on the row profile of the box's ink (the
//! pixels that differ from the box's ring median): the densest band of rows,
//! grown while rows keep at least half the band's typical density. Padding,
//! tilt and clamping add only empty rows, which the profile ignores. Sparse
//! rows above and below the body — accents, descenders, the few ascenders of
//! a lowercase sentence, a neighbouring line clipped by the padding — fall
//! below the density bar, and two lines merged into one box measure as one
//! line, because growth stops in the gap between them.

use image::RgbaImage;

use crate::line_pixels::{is_ink, Region};

/// Share of the body's median row density a row needs to belong to the body.
///
/// Rows inside the letters (horizontal bars, or two vertical strokes per
/// glyph) stay well above half of the median; rows crossed only by the odd
/// ascender, descender or accent fall far below it.
const BODY_ROW_SHARE: u64 = 2;

/// Height in raw pixels of the letters in `region`, or the region's own
/// height when it holds no ink to measure.
///
/// A solid block of ink `n` rows tall measures exactly `n`, so heights typed
/// in pixels in the editor keep their meaning.
pub(super) fn text_height(img: &RgbaImage, region: Region, background: [u8; 3]) -> u32 {
    let mut rows: Vec<u64> = (region.y0..region.y1)
        .map(|y| {
            let ink = (region.x0..region.x1).filter(|&x| {
                let [r, g, b, _] = img.get_pixel(x, y).0;
                is_ink([r, g, b], background)
            });
            ink.count() as u64
        })
        .collect();
    // Scene texture behind unboxed text shows up as ink in every row; the
    // emptiest row tells how much of it each row carries.
    let floor = rows.iter().copied().min().unwrap_or(0);
    for row in &mut rows {
        *row -= floor;
    }
    body_rows(&rows).unwrap_or_else(|| region.height())
}

/// Length of the letter body in a row profile, or `None` without ink.
fn body_rows(rows: &[u64]) -> Option<u32> {
    let total: u64 = rows.iter().sum();
    if total == 0 {
        return None;
    }
    // The middle half of the ink mass: wherever the line's body is, most of
    // the ink lies there, whatever sparse marks surround it.
    let core = mass_quantile(rows, total, 1, 4)..=mass_quantile(rows, total, 3, 4);
    let core_rows = &rows[core.clone()];
    let peak = core.start() + argmax(core_rows);
    let typical = median_nonzero(core_rows);
    let in_body = |row: u64| row > 0 && row * BODY_ROW_SHARE >= typical;

    let mut top = peak;
    while top > 0 && in_body(rows[top - 1]) {
        top -= 1;
    }
    let mut bottom = peak;
    while bottom + 1 < rows.len() && in_body(rows[bottom + 1]) {
        bottom += 1;
    }
    u32::try_from(bottom - top + 1).ok()
}

/// First row by which more than `num / den` of `total` ink has been seen.
fn mass_quantile(rows: &[u64], total: u64, num: u64, den: u64) -> usize {
    let mut seen = 0u64;
    for (index, &row) in rows.iter().enumerate() {
        seen += row;
        if seen * den > total * num {
            return index;
        }
    }
    rows.len() - 1
}

fn argmax(rows: &[u64]) -> usize {
    let mut best = 0;
    for (index, &row) in rows.iter().enumerate() {
        if row > rows[best] {
            best = index;
        }
    }
    best
}

/// Median of the non-empty rows, at least 1. A gap between two merged lines
/// would otherwise pull it towards zero and let every row into the body.
fn median_nonzero(rows: &[u64]) -> u64 {
    let mut filled: Vec<u64> = rows.iter().copied().filter(|&row| row > 0).collect();
    if filled.is_empty() {
        return 1;
    }
    filled.sort_unstable();
    filled[filled.len() / 2].max(1)
}

#[cfg(test)]
mod tests {
    use super::body_rows;

    #[test]
    fn a_solid_block_measures_its_exact_rows() {
        let rows = [0, 0, 50, 50, 50, 50, 50, 0];
        assert_eq!(body_rows(&rows), Some(5));
    }

    #[test]
    fn sparse_accent_and_descender_rows_are_not_body() {
        // Accent (4), x-height body (40ish), descender (6).
        let rows = [0, 4, 4, 0, 40, 30, 28, 30, 42, 6, 6, 0];
        assert_eq!(body_rows(&rows), Some(5));
    }

    #[test]
    fn two_merged_lines_measure_as_one() {
        let rows = [0, 30, 30, 30, 30, 0, 0, 0, 30, 30, 30, 30, 0];
        assert_eq!(body_rows(&rows), Some(4));
    }

    #[test]
    fn an_empty_profile_has_no_height() {
        assert_eq!(body_rows(&[0, 0, 0]), None);
    }
}
