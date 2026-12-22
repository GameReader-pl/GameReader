//! Differentiable Binarization post-processing: probability map → quads.
//!
//! PaddleOCR runs OpenCV `findContours` over the thresholded map, fits a
//! minimum-area rectangle per contour, scores it, and unclips it. We do the same
//! thing without a contour tracer: an 8-connected flood fill gives each blob's
//! per-row horizontal extent, and the convex hull of those extremes is exactly
//! the convex hull of the blob — every pixel between a row's leftmost and
//! rightmost is on the segment joining them, so it cannot be a hull vertex.
//!
//! That turns the per-blob point set from O(area) into O(height) and skips
//! border following entirely.

use crate::boxes::{unclip, HullScratch, Point, Quad};
use crate::error::{EngineError, EngineResult};
use crate::manifest::{DetSpec, ScoreMode};
use crate::tensor::TensorView;

/// One detected region in detector-input pixel space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoredQuad {
    /// The unclipped quadrilateral.
    pub quad: Quad,
    /// Mean probability, in `0..=1`.
    pub score: f32,
}

/// Reusable scratch buffers, so a steady-state frame allocates nothing.
#[derive(Debug, Default)]
pub struct DetPostprocess {
    visited: Vec<bool>,
    stack: Vec<u32>,
    row_min: Vec<u32>,
    row_max: Vec<u32>,
    hull_points: Vec<Point>,
    hull: HullScratch,
}

impl DetPostprocess {
    /// Creates the scratch. Allocates on first use.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Extracts scored quads from a `[1, 1, H, W]` probability map.
    ///
    /// Coordinates are in detector-input space; the caller scales them back.
    ///
    /// # Errors
    /// Returns [`EngineError::OutputShape`] if the tensor is not a single-plane
    /// map.
    pub fn extract(
        &mut self,
        probs: &TensorView<'_>,
        spec: &DetSpec,
    ) -> EngineResult<Vec<ScoredQuad>> {
        let shape = probs.shape();
        let (h, w) = match shape.rank() {
            4 => (shape.dim(2).unwrap_or(0), shape.dim(3).unwrap_or(0)),
            3 => (shape.dim(1).unwrap_or(0), shape.dim(2).unwrap_or(0)),
            2 => (shape.dim(0).unwrap_or(0), shape.dim(1).unwrap_or(0)),
            _ => {
                return Err(EngineError::OutputShape(format!(
                    "detector output {shape} is not a probability map"
                )))
            }
        };
        if h == 0 || w == 0 || probs.data().len() < h * w {
            return Err(EngineError::OutputShape(format!(
                "detector output {shape} has no usable plane"
            )));
        }
        // Only the first plane matters; a DB head emits one.
        let map = &probs.data()[..h * w];

        self.reset(w, h);
        let mut out = Vec::new();

        for start in 0..(w * h) {
            if self.visited[start] || map[start] < spec.thresh {
                continue;
            }
            let (y0, y1) = self.flood(map, w, h, start, spec.thresh);
            // Always drain the row extents, even once capped: leaving them set
            // would bleed this component's geometry into the next one.
            self.take_hull_points(y0, y1);
            if out.len() >= spec.max_candidates {
                continue;
            }
            if let Some(scored) = self.finish_component(map, w, h, spec) {
                out.push(scored);
            }
        }

        Ok(out)
    }

    fn reset(&mut self, w: usize, h: usize) {
        self.visited.clear();
        self.visited.resize(w * h, false);
        self.row_min.clear();
        self.row_min.resize(h, u32::MAX);
        self.row_max.clear();
        self.row_max.resize(h, 0);
        self.stack.clear();
    }

    /// 8-connected flood fill from `start`, recording each row's horizontal
    /// extent. Returns the component's first and last row.
    fn flood(
        &mut self,
        map: &[f32],
        w: usize,
        h: usize,
        start: usize,
        thresh: f32,
    ) -> (usize, usize) {
        self.stack.clear();
        self.stack.push(start as u32);
        self.visited[start] = true;

        let (mut y0, mut y1) = (h - 1, 0_usize);

        while let Some(index) = self.stack.pop() {
            let index = index as usize;
            let (x, y) = (index % w, index / w);

            let xv = x as u32;
            if self.row_min[y] == u32::MAX || xv < self.row_min[y] {
                self.row_min[y] = xv;
            }
            if xv > self.row_max[y] {
                self.row_max[y] = xv;
            }
            y0 = y0.min(y);
            y1 = y1.max(y);

            let x_lo = x.saturating_sub(1);
            let x_hi = (x + 1).min(w - 1);
            let y_lo = y.saturating_sub(1);
            let y_hi = (y + 1).min(h - 1);
            for ny in y_lo..=y_hi {
                for nx in x_lo..=x_hi {
                    let n = ny * w + nx;
                    if !self.visited[n] && map[n] >= thresh {
                        self.visited[n] = true;
                        self.stack.push(n as u32);
                    }
                }
            }
        }

        (y0, y1)
    }

    /// Converts the component's per-row extents into hull candidates, clearing
    /// the rows as it goes so the next component starts clean.
    fn take_hull_points(&mut self, y0: usize, y1: usize) {
        self.hull_points.clear();
        for y in y0..=y1 {
            if self.row_min[y] == u32::MAX {
                continue;
            }
            let (lo, hi) = (self.row_min[y] as f32, self.row_max[y] as f32);
            self.hull_points.push((lo, y as f32));
            if hi != lo {
                self.hull_points.push((hi, y as f32));
            }
            self.row_min[y] = u32::MAX;
            self.row_max[y] = 0;
        }
    }

    fn finish_component(
        &mut self,
        map: &[f32],
        w: usize,
        h: usize,
        spec: &DetSpec,
    ) -> Option<ScoredQuad> {
        let rect = self.hull.min_area_rect(&self.hull_points)?;
        let quad = rect.corners();
        if quad.short_side() < spec.min_box_side {
            return None;
        }

        let score = score_quad(map, w, h, &quad, spec.score_mode);
        if score < spec.box_thresh {
            return None;
        }

        let expanded = unclip(&quad, spec.unclip_ratio);
        // Re-fit after expansion, exactly as PaddleOCR does — the offset can
        // leave a slightly non-rectangular quad.
        let refitted = self.hull.min_area_rect(&expanded.points)?.corners();
        if refitted.short_side() < spec.min_box_side {
            return None;
        }
        Some(ScoredQuad {
            quad: refitted,
            score,
        })
    }
}

/// Mean probability over a quad.
///
/// `Fast` averages the axis-aligned bounding rect — one pass over a rectangle,
/// no rasterization. `Slow` tests each pixel against the quad itself, which
/// matters only for steeply rotated text.
fn score_quad(map: &[f32], w: usize, h: usize, quad: &Quad, mode: ScoreMode) -> f32 {
    let [left, top, right, bottom] = quad.bounds();
    let x0 = (left.floor().max(0.0) as usize).min(w.saturating_sub(1));
    let y0 = (top.floor().max(0.0) as usize).min(h.saturating_sub(1));
    let x1 = (right.ceil().max(0.0) as usize).min(w.saturating_sub(1));
    let y1 = (bottom.ceil().max(0.0) as usize).min(h.saturating_sub(1));
    if x1 < x0 || y1 < y0 {
        return 0.0;
    }

    let mut sum = 0.0_f32;
    let mut count = 0_usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            if mode == ScoreMode::Slow && !contains(quad, x as f32, y as f32) {
                continue;
            }
            sum += map[y * w + x];
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f32
    }
}

/// Point-in-convex-quad by consistent winding sign.
fn contains(quad: &Quad, x: f32, y: f32) -> bool {
    let mut positive = false;
    let mut negative = false;
    for i in 0..4 {
        let (ax, ay) = quad.points[i];
        let (bx, by) = quad.points[(i + 1) % 4];
        let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        if cross > 0.0 {
            positive = true;
        }
        if cross < 0.0 {
            negative = true;
        }
        if positive && negative {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tensor::Shape;

    fn spec() -> DetSpec {
        // Expansion is turned off so these tests assert on raw geometry; the
        // unclip behaviour has its own test.
        DetSpec {
            unclip_ratio: 0.0001,
            min_box_side: 1.0,
            ..DetSpec::default()
        }
    }

    /// Builds a `[1, 1, h, w]` map with `rects` filled at probability 0.9.
    fn map_with(w: usize, h: usize, rects: &[(usize, usize, usize, usize)]) -> (Vec<f32>, Shape) {
        let mut data = vec![0.0_f32; w * h];
        for &(x0, y0, x1, y1) in rects {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    data[y * w + x] = 0.9;
                }
            }
        }
        let shape = Shape::new(&[1, 1, h as i32, w as i32]).expect("valid shape");
        (data, shape)
    }

    fn extract(
        w: usize,
        h: usize,
        rects: &[(usize, usize, usize, usize)],
        spec: &DetSpec,
    ) -> Vec<ScoredQuad> {
        let (data, shape) = map_with(w, h, rects);
        let view = TensorView::new(&data, shape).expect("matching lengths");
        DetPostprocess::new()
            .extract(&view, spec)
            .expect("extracts")
    }

    #[test]
    fn a_single_blob_becomes_one_box_at_its_extent() {
        let boxes = extract(40, 20, &[(5, 4, 24, 11)], &spec());
        assert_eq!(boxes.len(), 1);
        let b = boxes[0].quad.bounds();
        assert!((b[0] - 5.0).abs() <= 1.0, "left {}", b[0]);
        assert!((b[1] - 4.0).abs() <= 1.0, "top {}", b[1]);
        assert!((b[2] - 24.0).abs() <= 1.0, "right {}", b[2]);
        assert!((b[3] - 11.0).abs() <= 1.0, "bottom {}", b[3]);
    }

    #[test]
    fn separated_blobs_become_separate_boxes() {
        let boxes = extract(60, 20, &[(2, 4, 12, 11), (30, 4, 45, 11)], &spec());
        assert_eq!(boxes.len(), 2);
    }

    #[test]
    fn diagonally_touching_blobs_merge_under_8_connectivity() {
        // (0..3, 0..3) and (4..7, 4..7) touch only at the (3,3)/(4,4) corner.
        // The merged region is half empty, so its mean probability lands near
        // 0.45; drop the score floor so this test measures connectivity alone.
        let mut s = spec();
        s.box_thresh = 0.05;
        let boxes = extract(20, 20, &[(0, 0, 3, 3), (4, 4, 7, 7)], &s);
        assert_eq!(boxes.len(), 1, "8-connectivity should join these");

        // And the merged box must span both blobs.
        let b = boxes[0].quad.bounds();
        assert!(b[0] <= 0.5 && b[1] <= 0.5, "top-left {b:?}");
        assert!(b[2] >= 6.5 && b[3] >= 6.5, "bottom-right {b:?}");
    }

    #[test]
    fn sub_threshold_pixels_are_ignored() {
        let mut data = vec![0.0_f32; 20 * 20];
        for y in 2..8 {
            for x in 2..12 {
                data[y * 20 + x] = 0.1; // below the 0.2 default
            }
        }
        let shape = Shape::new(&[1, 1, 20, 20]).expect("valid shape");
        let view = TensorView::new(&data, shape).expect("matching lengths");
        let boxes = DetPostprocess::new()
            .extract(&view, &spec())
            .expect("extracts");
        assert!(boxes.is_empty());
    }

    #[test]
    fn boxes_below_the_short_side_floor_are_dropped() {
        let mut s = spec();
        s.min_box_side = 6.0;
        // 20 wide but only 2 tall.
        let boxes = extract(40, 20, &[(5, 5, 24, 6)], &s);
        assert!(boxes.is_empty());
    }

    #[test]
    fn boxes_below_the_score_floor_are_dropped() {
        let mut s = spec();
        s.box_thresh = 0.95; // blobs are filled at 0.9
        let boxes = extract(40, 20, &[(5, 4, 24, 11)], &s);
        assert!(boxes.is_empty());
    }

    #[test]
    fn score_reflects_the_probability_of_the_region() {
        let boxes = extract(40, 20, &[(5, 4, 24, 11)], &spec());
        assert_eq!(boxes.len(), 1);
        assert!(
            (boxes[0].score - 0.9).abs() < 0.05,
            "score {}",
            boxes[0].score
        );
    }

    #[test]
    fn unclip_expands_the_returned_box() {
        let mut s = spec();
        s.unclip_ratio = 1.4;
        let tight = extract(60, 40, &[(20, 15, 39, 24)], &spec());
        let expanded = extract(60, 40, &[(20, 15, 39, 24)], &s);
        assert_eq!(tight.len(), 1);
        assert_eq!(expanded.len(), 1);
        let t = tight[0].quad.bounds();
        let e = expanded[0].quad.bounds();
        assert!(e[0] < t[0] && e[1] < t[1], "should grow up-left");
        assert!(e[2] > t[2] && e[3] > t[3], "should grow down-right");
    }

    #[test]
    fn max_candidates_caps_the_output() {
        let mut s = spec();
        s.max_candidates = 2;
        let rects: Vec<(usize, usize, usize, usize)> =
            (0..5).map(|i| (i * 12, 4, i * 12 + 8, 11)).collect();
        let boxes = extract(80, 20, &rects, &s);
        assert_eq!(boxes.len(), 2);
    }

    #[test]
    fn an_empty_map_yields_nothing() {
        let boxes = extract(32, 32, &[], &spec());
        assert!(boxes.is_empty());
    }

    #[test]
    fn a_malformed_output_shape_is_reported() {
        let data = vec![0.0_f32; 4];
        let shape = Shape::new(&[4]).expect("valid shape");
        let view = TensorView::new(&data, shape).expect("matching lengths");
        assert!(DetPostprocess::new().extract(&view, &spec()).is_err());
    }

    #[test]
    fn scratch_is_reused_across_frames_without_leaking_state() {
        let (data, shape) = map_with(40, 20, &[(5, 4, 24, 11)]);
        let view = TensorView::new(&data, shape).expect("matching lengths");
        let mut post = DetPostprocess::new();
        let first = post.extract(&view, &spec()).expect("extracts");
        let second = post.extract(&view, &spec()).expect("extracts");
        assert_eq!(first.len(), second.len());
        assert_eq!(first[0].quad.bounds(), second[0].quad.bounds());
    }
}
