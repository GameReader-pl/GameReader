//! Row-wise access to an RGBA crop, with the neighbourhood lookups the
//! outline rule needs. The legacy gate does not use it: it never needs
//! coordinates, and keeps its original flat scan.

use std::ops::ControlFlow;

use gr_core::{OutlineRule, SubtitleSignal};
use image::RgbaImage;

pub(super) struct Pixels<'a> {
    raw: &'a [u8],
    width: usize,
    height: usize,
}

impl<'a> Pixels<'a> {
    pub(super) fn new(rgba: &'a RgbaImage) -> Self {
        Self {
            raw: rgba.as_raw(),
            width: rgba.width() as usize,
            height: rgba.height() as usize,
        }
    }

    #[inline]
    fn rgb(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 4;
        [self.raw[i], self.raw[i + 1], self.raw[i + 2]]
    }

    /// Calls `visit(x, y, rgb)` for every pixel in row order; stops early when
    /// it returns `Break`.
    pub(super) fn scan<B>(
        &self,
        mut visit: impl FnMut(usize, usize, [u8; 3]) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        if self.width == 0 {
            return ControlFlow::Continue(());
        }
        let rows = self.raw.chunks_exact(self.width * 4).take(self.height);
        for (y, row) in rows.enumerate() {
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                visit(x, y, [px[0], px[1], px[2]])?;
            }
        }
        ControlFlow::Continue(())
    }

    /// `true` when the pixel at `(x, y)` (colour `rgb`) counts for `signal`:
    /// it matches the colour model and, when the signal requires one, has an
    /// outline neighbour.
    #[inline]
    pub(super) fn hits(&self, signal: &SubtitleSignal, x: usize, y: usize, rgb: [u8; 3]) -> bool {
        let [r, g, b] = rgb;
        if !signal.matches(r, g, b) {
            return false;
        }
        match &signal.outline {
            None => true,
            Some(rule) => self.has_outline(rule, x, y, rgb),
        }
    }

    // Only reached for pixels that already match the signal colour, so the
    // neighbourhood read costs nothing on the (usually large) rest of the ROI.
    fn has_outline(&self, rule: &OutlineRule, x: usize, y: usize, centre: [u8; 3]) -> bool {
        let radius = usize::from(rule.radius);
        let x_range = x.saturating_sub(radius)..=(x + radius).min(self.width - 1);
        let y_range = y.saturating_sub(radius)..=(y + radius).min(self.height - 1);
        for ny in y_range {
            for nx in x_range.clone() {
                if (nx, ny) != (x, y) && rule.is_outline(centre, self.rgb(nx, ny)) {
                    return true;
                }
            }
        }
        false
    }
}
