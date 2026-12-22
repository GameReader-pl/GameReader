//! Thresholds authored in pixels on the reference screenshot hold at exactly
//! those pixels in the live gates, at N − 1, N and N + 1. Each threshold is
//! encoded the way the preset editor encodes it (`editor_encoding`) on a
//! 1600×200 ROI crop, the size of a 1080p subtitle band.

use gr_core::{
    LineAppearance, LineHeightRange, MaskTerm, MaskVariant, SignalCombinator,
    SubtitleDetectionConfig, SubtitleSignal,
};
use gr_ocr::line_appearance;
use gr_ocr::signal_mask::{self, SignalVerdict};
use gr_ocr::DetectedCrop;
use image::{DynamicImage, Rgba, RgbaImage};

mod editor_encoding;

use editor_encoding::{ceiling_share, floor_share};

const ROI_W: u32 = 1600;
const ROI_H: u32 = 200;
const AREA: u32 = ROI_W * ROI_H;

/// A dark ROI crop with `count` white pixels filled row by row from (100, 50)
/// in a 400-px-wide block, the way subtitle glyphs cluster.
fn crop_with_white(count: u32) -> DynamicImage {
    let mut img = RgbaImage::from_pixel(ROI_W, ROI_H, Rgba([12, 14, 18, 255]));
    for i in 0..count {
        img.put_pixel(100 + i % 400, 50 + i / 400, Rgba([255, 255, 255, 255]));
    }
    DynamicImage::ImageRgba8(img)
}

fn white() -> SubtitleSignal {
    SubtitleSignal::new([255, 255, 255], 0)
}

fn verdict(count: u32, cfg: &SubtitleDetectionConfig) -> SignalVerdict {
    let img = crop_with_white(count);
    let verdict = signal_mask::evaluate(&img, cfg).verdict;
    assert_eq!(
        signal_mask::passes_fast(&img, cfg),
        verdict.is_pass(),
        "the fast path must agree with evaluate at {count} px"
    );
    verdict
}

#[test]
fn mask_floor_of_300_px_passes_at_300_and_not_at_299() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![white()],
        combinator: SignalCombinator::Any,
        min_ratio: Some(floor_share(300, AREA)),
        ..SubtitleDetectionConfig::default()
    };
    cfg.validate().expect("the floor is valid");
    assert_eq!(verdict(299, &cfg), SignalVerdict::BelowFloor);
    assert_eq!(verdict(300, &cfg), SignalVerdict::Pass);
    assert_eq!(verdict(301, &cfg), SignalVerdict::Pass);
}

#[test]
fn colour_ceiling_of_5000_px_holds_at_5000_and_refuses_5001() {
    let mut signal = white();
    signal.max_ratio = Some(ceiling_share(5000, AREA));
    let cfg = SubtitleDetectionConfig {
        signals: vec![signal],
        combinator: SignalCombinator::Any,
        min_ratio: Some(floor_share(1, AREA)),
        ..SubtitleDetectionConfig::default()
    };
    cfg.validate().expect("the ceiling is valid");
    assert_eq!(verdict(4999, &cfg), SignalVerdict::Pass);
    assert_eq!(verdict(5000, &cfg), SignalVerdict::Pass);
    assert_eq!(
        verdict(5001, &cfg),
        SignalVerdict::AboveCeiling { signal: 0 }
    );
}

#[test]
fn variant_term_from_300_to_5000_px_is_inclusive_at_both_ends() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![white()],
        combinator: SignalCombinator::Any,
        min_ratio: Some(floor_share(300, AREA)),
        variants: vec![MaskVariant {
            terms: vec![MaskTerm {
                signals: vec![0],
                min_ratio: floor_share(300, AREA),
                max_ratio: Some(ceiling_share(5000, AREA)),
            }],
        }],
        ..SubtitleDetectionConfig::default()
    };
    cfg.validate().expect("the variant is valid");
    assert!(
        !verdict(299, &cfg).is_pass(),
        "299 px is under the term floor"
    );
    assert_eq!(verdict(300, &cfg), SignalVerdict::Pass);
    assert_eq!(verdict(5000, &cfg), SignalVerdict::Pass);
    assert_eq!(verdict(5001, &cfg), SignalVerdict::NoVariant);
}

fn crop_at(bbox: [f64; 4]) -> DetectedCrop {
    DetectedCrop {
        image: DynamicImage::new_rgba8(1, 1),
        bbox,
    }
}

/// A dark ROI with one white line of letters per height, each `h` px tall
/// and 200 px wide side by side, and the boxes a detector draws around them:
/// padded 12 px above and below, so the box is never the letter height.
fn lines_of_heights(heights: &[u32]) -> (DynamicImage, Vec<[f64; 4]>) {
    let mut img = RgbaImage::from_pixel(ROI_W, ROI_H, Rgba([0, 0, 0, 255]));
    let mut boxes = Vec::new();
    for (i, &h) in heights.iter().enumerate() {
        let x0 = 20 + i as u32 * 250;
        for y in 60..60 + h {
            for x in x0..x0 + 200 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        boxes.push([
            f64::from(x0) - 12.0,
            48.0,
            f64::from(x0) + 212.0,
            72.0 + f64::from(h),
        ]);
    }
    (DynamicImage::ImageRgba8(img), boxes)
}

fn height_rule() -> LineAppearance {
    LineAppearance {
        height: Some(LineHeightRange {
            min_ratio: floor_share(20, ROI_H),
            max_ratio: ceiling_share(40, ROI_H),
        }),
        ..LineAppearance::default()
    }
}

#[test]
fn line_height_from_20_to_40_px_keeps_exactly_20_through_40() {
    let rule = height_rule();
    rule.validate().expect("the height range is valid");
    let heights = [19_u32, 20, 21, 39, 40, 41];
    let (raw, boxes) = lines_of_heights(&heights);
    let crops = boxes.into_iter().map(crop_at).collect();
    let split = line_appearance::split_by_appearance(&raw, ROI_W, ROI_H, crops, &rule);
    let kept: Vec<u32> = split
        .kept
        .iter()
        .map(|c| (c.bbox[3] - c.bbox[1]) as u32 - 24)
        .collect();
    assert_eq!(kept, vec![20, 21, 39, 40]);
}

#[test]
fn line_height_holds_after_a_preprocessing_rescale() {
    // A Resize step doubles the prepared image; boxes come back in its
    // coordinates and are mapped onto the raw crop, so pixels stay raw pixels.
    let (raw, boxes) = lines_of_heights(&[19, 20, 40, 41]);
    let crops = boxes
        .into_iter()
        .map(|b| crop_at(b.map(|v| v * 2.0)))
        .collect();
    let split =
        line_appearance::split_by_appearance(&raw, ROI_W * 2, ROI_H * 2, crops, &height_rule());
    let kept: Vec<u32> = split
        .kept
        .iter()
        .map(|c| ((c.bbox[3] - c.bbox[1]) / 2.0) as u32 - 24)
        .collect();
    assert_eq!(kept, vec![20, 40]);
}
