//! Exhaustive check of the preset editor's pixel encoding against the runtime
//! gates: a threshold typed as N px is stored as the share `(N ∓ 0.5) / size`
//! (`src/lib/components/preset-editor/pixel-share.ts`) and must mean exactly
//! N px to the gate on that size. A negative control proves the sweep can see
//! the off-by-one a naive `N / size` encoding causes.

use gr_core::{
    LineAppearance, LineHeightRange, SignalCombinator, SubtitleDetectionConfig, SubtitleSignal,
};
use gr_ocr::line_appearance;
use gr_ocr::DetectedCrop;
use image::{DynamicImage, Rgba, RgbaImage};

mod editor_encoding;

use editor_encoding::{ceiling_share, floor_share};

fn floor_of(share: f32, size: u32) -> u32 {
    SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([255, 255, 255], 0)],
        combinator: SignalCombinator::Any,
        min_ratio: Some(share),
        ..SubtitleDetectionConfig::default()
    }
    .floor_pixels(size)
}

fn ceiling_of(share: f32, size: u32) -> u32 {
    let mut signal = SubtitleSignal::new([255, 255, 255], 0);
    signal.max_ratio = Some(share);
    SubtitleDetectionConfig::ceiling_pixels(&signal, size).expect("the signal has a ceiling")
}

/// Area counts swept: every count up to 1000, then a stride across the ROI.
fn area_counts(area: u32) -> Vec<u32> {
    let stride = (area / 20_000).max(1);
    let mut counts: Vec<u32> = (0..=1000.min(area)).collect();
    counts.extend((0..=area).step_by(stride as usize));
    counts.extend([area.saturating_sub(1), area]);
    counts
}

/// ROI areas from 720p to 4K plus odd and tiny ones.
const AREAS: [u32; 9] = [
    1,
    2,
    97,
    776 * 150,
    1166 * 225,
    1600 * 200,
    1555 * 300,
    2333 * 450,
    3840 * 2160,
];

#[test]
fn every_area_floor_and_ceiling_round_trips_through_the_gate() {
    for area in AREAS {
        for px in area_counts(area) {
            assert_eq!(
                floor_of(floor_share(px, area), area),
                px,
                "floor {px} of {area}"
            );
            assert_eq!(
                ceiling_of(ceiling_share(px, area), area),
                px,
                "ceiling {px} of {area}"
            );
        }
    }
}

/// One appearance check per ROI height, reused for every box on it.
struct HeightGate {
    raw: DynamicImage,
    height: u32,
}

impl HeightGate {
    fn new(height: u32) -> Self {
        Self {
            raw: DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, height, Rgba([0, 0, 0, 255]))),
            height,
        }
    }

    /// Line heights in `lines` that `[min_share, max_share]` keeps, through
    /// the live `split_by_appearance`.
    fn kept(&self, min_share: f32, max_share: f32, lines: &[u32]) -> Vec<u32> {
        let rule = LineAppearance {
            height: Some(LineHeightRange {
                min_ratio: min_share,
                max_ratio: max_share,
            }),
            ..LineAppearance::default()
        };
        let crops: Vec<DetectedCrop> = lines
            .iter()
            .map(|&h| DetectedCrop {
                image: DynamicImage::new_rgba8(1, 1),
                bbox: [0.0, 0.0, 1.0, f64::from(h)],
            })
            .collect();
        line_appearance::split_by_appearance(&self.raw, 1, self.height, crops, &rule)
            .kept
            .iter()
            // `bbox` is in raw pixels here (scale 1), so its bottom is the height.
            .map(|crop| crop.bbox[3] as u32)
            .collect()
    }
}

#[test]
fn every_line_height_bound_is_inclusive_at_exactly_its_pixels() {
    // Every ROI height up to 1440 px, then 4K and 8K full-screen heights.
    let heights = (1..=1440_u32).chain([2160, 4320]);
    for roi_height in heights {
        let gate = HeightGate::new(roi_height);
        for n in 1..=roi_height {
            let neighbours: Vec<u32> = [n - 1, n, n + 1]
                .into_iter()
                .filter(|&h| h >= 1 && h <= roi_height)
                .collect();
            // Min n: n and above are kept, n − 1 is not.
            let kept_min = gate.kept(floor_share(n, roi_height), 1.0, &neighbours);
            let expected_min: Vec<u32> = neighbours.iter().copied().filter(|&h| h >= n).collect();
            assert_eq!(
                kept_min, expected_min,
                "min {n} px of a {roi_height}-px ROI"
            );
            // Max n: n and below are kept, n + 1 is not.
            let kept_max = gate.kept(0.0, ceiling_share(n, roi_height), &neighbours);
            let expected_max: Vec<u32> = neighbours.iter().copied().filter(|&h| h <= n).collect();
            assert_eq!(
                kept_max, expected_max,
                "max {n} px of a {roi_height}-px ROI"
            );
        }
    }
}

#[test]
fn negative_control_naive_shares_lose_pixels() {
    // Without the half-pixel midpoint the f32 share lands on either side of N.
    // If this ever stops failing, the sweeps above no longer prove anything.
    let naive = |px: u32, size: u32| (f64::from(px) / f64::from(size)) as f32;
    let mut floor_misses = 0_u32;
    let mut ceiling_misses = 0_u32;
    for size in 1..=2160_u32 {
        for px in 1..=size {
            if floor_of(naive(px, size), size) != px {
                floor_misses += 1;
            }
            if ceiling_of(naive(px, size), size) != px {
                ceiling_misses += 1;
            }
        }
    }
    assert!(
        floor_misses > 0 && ceiling_misses > 0,
        "the naive encoding never missed (floor {floor_misses}, ceiling {ceiling_misses}); \
         the control no longer shows why the midpoint is needed"
    );
}
