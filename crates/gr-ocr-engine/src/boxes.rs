//! Geometry for turning a blob of text pixels into a quadrilateral: convex
//! hull, minimum-area enclosing rectangle, and the Vatti-style outward offset
//! that DB calls "unclip".

/// A point in detector-input pixel space.
pub type Point = (f32, f32);

/// A quadrilateral, ordered top-left, top-right, bottom-right, bottom-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    /// The four corners, in reading order starting from top-left.
    pub points: [Point; 4],
}

impl Quad {
    /// Builds a quad from four corners and normalizes their order.
    #[must_use]
    pub fn new(points: [Point; 4]) -> Self {
        Self {
            points: order_corners(points),
        }
    }

    /// The axis-aligned bounding box as `[left, top, right, bottom]`.
    #[must_use]
    pub fn bounds(&self) -> [f32; 4] {
        let xs = self.points.map(|p| p.0);
        let ys = self.points.map(|p| p.1);
        [
            xs.iter().copied().fold(f32::INFINITY, f32::min),
            ys.iter().copied().fold(f32::INFINITY, f32::min),
            xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            ys.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        ]
    }

    /// Perimeter length.
    #[must_use]
    pub fn perimeter(&self) -> f32 {
        (0..4)
            .map(|i| distance(self.points[i], self.points[(i + 1) % 4]))
            .sum()
    }

    /// Absolute area, via the shoelace formula.
    #[must_use]
    pub fn area(&self) -> f32 {
        let mut sum = 0.0;
        for i in 0..4 {
            let (x1, y1) = self.points[i];
            let (x2, y2) = self.points[(i + 1) % 4];
            sum += x1 * y2 - x2 * y1;
        }
        (sum / 2.0).abs()
    }

    /// Length of the shorter side of the quad's own edges. DB drops boxes whose
    /// short side is below a floor, which is what filters speckle.
    #[must_use]
    pub fn short_side(&self) -> f32 {
        (0..4)
            .map(|i| distance(self.points[i], self.points[(i + 1) % 4]))
            .fold(f32::INFINITY, f32::min)
    }

    /// Scales every coordinate, for mapping detector pixels back to source
    /// pixels.
    #[must_use]
    pub fn scaled(&self, sx: f32, sy: f32) -> Self {
        Self {
            points: self.points.map(|(x, y)| (x * sx, y * sy)),
        }
    }

    /// Clamps every coordinate into `[0, w] x [0, h]`.
    #[must_use]
    pub fn clamped(&self, w: f32, h: f32) -> Self {
        Self {
            points: self.points.map(|(x, y)| (x.clamp(0.0, w), y.clamp(0.0, h))),
        }
    }
}

/// A minimum-area enclosing rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RotatedRect {
    /// Centre point.
    pub center: Point,
    /// Extents along the rectangle's own axes, `(width, height)`.
    pub size: (f32, f32),
    /// Rotation of the width axis, in radians.
    pub angle: f32,
}

impl RotatedRect {
    /// The four corners.
    #[must_use]
    pub fn corners(&self) -> Quad {
        let (cx, cy) = self.center;
        let (hw, hh) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let (sin, cos) = self.angle.sin_cos();
        let corner = |dx: f32, dy: f32| (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
        Quad::new([
            corner(-hw, -hh),
            corner(hw, -hh),
            corner(hw, hh),
            corner(-hw, hh),
        ])
    }
}

fn distance(a: Point, b: Point) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn cross(o: Point, a: Point, b: Point) -> f32 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Convex hull and minimum-area rectangle, over reusable buffers.
///
/// Detection fits a rectangle twice per connected component — once to the blob
/// and once to the unclipped quad — and a naive fit allocates a sort buffer and
/// a hull buffer each time. Carrying the buffers on the caller instead is what
/// makes a steady-state frame allocation-free, so it is the only shape this is
/// offered in: a parameterless `min_area_rect(&[Point])` would read better but
/// nothing in the crate could afford to call it.
#[derive(Debug, Default)]
pub struct HullScratch {
    sorted: Vec<Point>,
    hull: Vec<Point>,
}

impl HullScratch {
    /// Convex hull by Andrew's monotone chain, counter-clockwise in screen
    /// coordinates (y down), left in `self.hull`.
    ///
    /// Fewer than three distinct points leaves them as they are — a point or a
    /// segment has no hull, and the caller rejects it on size.
    fn build_hull(&mut self, points: &[Point]) {
        self.hull.clear();
        if points.len() < 3 {
            self.hull.extend_from_slice(points);
            return;
        }

        self.sorted.clear();
        self.sorted.extend_from_slice(points);
        self.sorted.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        self.sorted.dedup();
        if self.sorted.len() < 3 {
            self.hull.extend_from_slice(&self.sorted);
            return;
        }

        let hull = &mut self.hull;
        for &p in &self.sorted {
            while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        let lower_len = hull.len() + 1;
        for &p in self.sorted.iter().rev().skip(1) {
            while hull.len() >= lower_len
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }

    /// Minimum-area enclosing rectangle, by rotating calipers over the hull
    /// edges.
    ///
    /// The optimal rectangle always has one side flush with a hull edge, so
    /// trying each edge's orientation and keeping the smallest area is exact.
    pub fn min_area_rect(&mut self, points: &[Point]) -> Option<RotatedRect> {
        self.build_hull(points);
        min_area_rect_of_hull(&self.hull)
    }
}

/// The calipers sweep itself, over an already-built hull.
fn min_area_rect_of_hull(hull: &[Point]) -> Option<RotatedRect> {
    if hull.is_empty() {
        return None;
    }
    if hull.len() < 3 {
        // Degenerate: a point or a segment. Fall back to the axis-aligned box so
        // callers still get something they can reject on size.
        let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for (x, y) in hull {
            min_x = min_x.min(*x);
            max_x = max_x.max(*x);
            min_y = min_y.min(*y);
            max_y = max_y.max(*y);
        }
        return Some(RotatedRect {
            center: ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0),
            size: (max_x - min_x, max_y - min_y),
            angle: 0.0,
        });
    }

    let mut best: Option<(f32, RotatedRect)> = None;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let edge = (b.0 - a.0, b.1 - a.1);
        let len = (edge.0 * edge.0 + edge.1 * edge.1).sqrt();
        if len <= f32::EPSILON {
            continue;
        }
        let (ux, uy) = (edge.0 / len, edge.1 / len);
        // Project every hull point onto the edge direction and its normal.
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for &(px, py) in hull {
            let u = px * ux + py * uy;
            let v = -px * uy + py * ux;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        let (w, h) = (max_u - min_u, max_v - min_v);
        let area = w * h;
        if best.as_ref().is_none_or(|(best_area, _)| area < *best_area) {
            // Centre back in world coordinates: undo the (u, v) rotation.
            let cu = (min_u + max_u) / 2.0;
            let cv = (min_v + max_v) / 2.0;
            let center = (cu * ux - cv * uy, cu * uy + cv * ux);
            best = Some((
                area,
                RotatedRect {
                    center,
                    size: (w, h),
                    angle: uy.atan2(ux),
                },
            ));
        }
    }
    best.map(|(_, rect)| rect)
}

/// Expands a quad outward, the way DB's `unclip` step does.
///
/// PaddleOCR offsets the polygon with pyclipper by `area * ratio / perimeter`
/// and then re-fits a minimum-area rectangle. Offsetting each edge along its
/// outward normal and intersecting neighbours (a miter join) gives the same
/// result for a convex quad, minus pyclipper's rounded corners — which the
/// re-fit discards anyway.
#[must_use]
pub fn unclip(quad: &Quad, ratio: f32) -> Quad {
    let perimeter = quad.perimeter();
    if perimeter <= f32::EPSILON {
        return *quad;
    }
    let distance = quad.area() * ratio / perimeter;
    if distance <= 0.0 {
        return *quad;
    }

    // Screen coordinates have y down, so the polygon produced by `order_corners`
    // winds clockwise; its outward normal is the left normal of each edge.
    let mut offset_edges = [((0.0_f32, 0.0_f32), (0.0_f32, 0.0_f32)); 4];
    for (i, edge) in offset_edges.iter_mut().enumerate() {
        let a = quad.points[i];
        let b = quad.points[(i + 1) % 4];
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len = (ex * ex + ey * ey).sqrt();
        if len <= f32::EPSILON {
            return *quad;
        }
        let normal = (ey / len, -ex / len);
        *edge = (
            (a.0 + normal.0 * distance, a.1 + normal.1 * distance),
            (b.0 + normal.0 * distance, b.1 + normal.1 * distance),
        );
    }

    let mut corners = [(0.0_f32, 0.0_f32); 4];
    for i in 0..4 {
        let prev = offset_edges[(i + 3) % 4];
        let cur = offset_edges[i];
        corners[i] = line_intersection(prev.0, prev.1, cur.0, cur.1).unwrap_or(quad.points[i]);
    }
    Quad::new(corners)
}

fn line_intersection(p1: Point, p2: Point, p3: Point, p4: Point) -> Option<Point> {
    let d1 = (p2.0 - p1.0, p2.1 - p1.1);
    let d2 = (p4.0 - p3.0, p4.1 - p3.1);
    let denom = d1.0 * d2.1 - d1.1 * d2.0;
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = ((p3.0 - p1.0) * d2.1 - (p3.1 - p1.1) * d2.0) / denom;
    Some((p1.0 + d1.0 * t, p1.1 + d1.1 * t))
}

/// Orders four corners as top-left, top-right, bottom-right, bottom-left.
///
/// Sorting by x and then splitting each pair by y is the same rule OpenCV-based
/// PaddleOCR ports use, and it is stable for the near-axis-aligned quads
/// subtitle text produces.
fn order_corners(mut points: [Point; 4]) -> [Point; 4] {
    points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let (mut left, mut right) = ([points[0], points[1]], [points[2], points[3]]);
    if left[0].1 > left[1].1 {
        left.swap(0, 1);
    }
    if right[0].1 > right[1].1 {
        right.swap(0, 1);
    }
    [left[0], right[0], right[1], left[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// The fit, for tests that care about the geometry rather than the reuse.
    fn min_area_rect(points: &[Point]) -> Option<RotatedRect> {
        HullScratch::default().min_area_rect(points)
    }

    fn convex_hull(points: &[Point]) -> Vec<Point> {
        let mut scratch = HullScratch::default();
        scratch.build_hull(points);
        scratch.hull.clone()
    }

    #[test]
    fn convex_hull_drops_interior_points() {
        let pts = vec![
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (5.0, 5.0), // interior
        ];
        let hull = convex_hull(&pts);
        assert_eq!(hull.len(), 4);
        assert!(!hull.contains(&(5.0, 5.0)));
    }

    #[test]
    fn min_area_rect_recovers_an_axis_aligned_box() {
        let pts = vec![(2.0, 3.0), (12.0, 3.0), (12.0, 9.0), (2.0, 9.0)];
        let rect = min_area_rect(&pts).expect("has a rect");
        let (w, h) = (rect.size.0.max(rect.size.1), rect.size.0.min(rect.size.1));
        assert!(approx(w, 10.0, 0.01), "width {w}");
        assert!(approx(h, 6.0, 0.01), "height {h}");
        assert!(approx(rect.center.0, 7.0, 0.01));
        assert!(approx(rect.center.1, 6.0, 0.01));
    }

    #[test]
    fn min_area_rect_beats_the_axis_aligned_box_on_a_rotated_square() {
        // A square rotated 45 degrees: side 10*sqrt(2)/2 ~ 7.07, area ~50.
        // The axis-aligned box would be 10x10 = 100.
        let pts = vec![(5.0, 0.0), (10.0, 5.0), (5.0, 10.0), (0.0, 5.0)];
        let rect = min_area_rect(&pts).expect("has a rect");
        let area = rect.size.0 * rect.size.1;
        assert!(approx(area, 50.0, 0.5), "area {area}");
    }

    #[test]
    fn rotated_rect_round_trips_through_its_corners() {
        let pts = vec![(2.0, 3.0), (12.0, 3.0), (12.0, 9.0), (2.0, 9.0)];
        let rect = min_area_rect(&pts).expect("has a rect");
        let quad = rect.corners();
        let b = quad.bounds();
        assert!(approx(b[0], 2.0, 0.01) && approx(b[1], 3.0, 0.01));
        assert!(approx(b[2], 12.0, 0.01) && approx(b[3], 9.0, 0.01));
    }

    #[test]
    fn quad_orders_corners_clockwise_from_top_left() {
        // Fed in deliberately scrambled.
        let q = Quad::new([(10.0, 10.0), (0.0, 0.0), (0.0, 10.0), (10.0, 0.0)]);
        assert_eq!(q.points[0], (0.0, 0.0));
        assert_eq!(q.points[1], (10.0, 0.0));
        assert_eq!(q.points[2], (10.0, 10.0));
        assert_eq!(q.points[3], (0.0, 10.0));
    }

    #[test]
    fn quad_reports_area_perimeter_and_short_side() {
        let q = Quad::new([(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0)]);
        assert!(approx(q.area(), 40.0, 0.01));
        assert!(approx(q.perimeter(), 28.0, 0.01));
        assert!(approx(q.short_side(), 4.0, 0.01));
        assert_eq!(q.bounds(), [0.0, 0.0, 10.0, 4.0]);
    }

    #[test]
    fn unclip_expands_by_the_paddle_formula() {
        // 10x4 box: area 40, perimeter 28, ratio 1.4 -> d = 40*1.4/28 = 2.0.
        let q = Quad::new([(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0)]);
        let out = unclip(&q, 1.4);
        let b = out.bounds();
        assert!(approx(b[0], -2.0, 0.01), "left {}", b[0]);
        assert!(approx(b[1], -2.0, 0.01), "top {}", b[1]);
        assert!(approx(b[2], 12.0, 0.01), "right {}", b[2]);
        assert!(approx(b[3], 6.0, 0.01), "bottom {}", b[3]);
    }

    #[test]
    fn unclip_is_a_no_op_for_a_degenerate_quad() {
        let q = Quad::new([(1.0, 1.0), (1.0, 1.0), (1.0, 1.0), (1.0, 1.0)]);
        assert_eq!(unclip(&q, 1.4), q);
    }

    #[test]
    fn scaling_and_clamping_map_back_to_source_pixels() {
        let q = Quad::new([(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0)]);
        let s = q.scaled(2.0, 3.0);
        assert_eq!(s.bounds(), [0.0, 0.0, 20.0, 12.0]);
        let c = s.clamped(15.0, 15.0);
        assert_eq!(c.bounds(), [0.0, 0.0, 15.0, 12.0]);
    }

    #[test]
    fn a_reused_scratch_never_leaks_one_components_geometry_into_the_next() {
        // Point sets of very different sizes in sequence, because the whole
        // risk of reusing buffers is leftovers bleeding across calls. Each
        // answer must match what a fresh scratch produces for the same input.
        let sets: Vec<Vec<Point>> = vec![
            vec![(2.0, 3.0), (12.0, 3.0), (12.0, 9.0), (2.0, 9.0)],
            vec![(5.0, 0.0), (10.0, 5.0), (5.0, 10.0), (0.0, 5.0)],
            vec![(0.0, 0.0)],
            vec![],
            vec![(1.0, 1.0), (1.0, 5.0)],
            (0..40).map(|i| (i as f32, (i % 7) as f32)).collect(),
            vec![(2.0, 3.0), (12.0, 3.0), (12.0, 9.0), (2.0, 9.0)],
        ];

        let mut reused = HullScratch::default();
        for _ in 0..3 {
            for points in &sets {
                let mut fresh = HullScratch::default();
                assert_eq!(
                    reused.min_area_rect(points),
                    fresh.min_area_rect(points),
                    "rect for {points:?}"
                );
                assert_eq!(reused.hull, fresh.hull, "hull for {points:?}");
            }
        }
    }

    #[test]
    fn the_scratch_stops_allocating_once_it_has_seen_the_largest_component() {
        let big: Vec<Point> = (0..200).map(|i| (i as f32, (i % 11) as f32)).collect();
        let small: Vec<Point> = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)];

        let mut scratch = HullScratch::default();
        scratch.min_area_rect(&big);
        scratch.min_area_rect(&small);
        let warm = (scratch.sorted.capacity(), scratch.hull.capacity());

        for _ in 0..5 {
            scratch.min_area_rect(&small);
            scratch.min_area_rect(&big);
        }
        assert_eq!(
            (scratch.sorted.capacity(), scratch.hull.capacity()),
            warm,
            "steady state must not touch the allocator"
        );
    }

    #[test]
    fn min_area_rect_handles_degenerate_input() {
        assert!(min_area_rect(&[]).is_none());
        let single = min_area_rect(&[(3.0, 4.0)]).expect("has a rect");
        assert_eq!(single.size, (0.0, 0.0));
    }
}
