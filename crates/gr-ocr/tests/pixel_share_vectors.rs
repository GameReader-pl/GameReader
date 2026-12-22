//! Runs the pixel ↔ share vectors shared with the preset editor
//! (`src/lib/components/preset-editor/pixel-share.ts`): every share the
//! editor writes for "N px" must mean exactly N px to the runtime gates on a
//! ROI of that size. Vitest checks the editor still writes these shares.

use std::fs;
use std::path::Path;

use gr_core::{
    LineAppearance, LineHeightRange, MaskTerm, SignalCombinator, SubtitleDetectionConfig,
    SubtitleSignal,
};
use gr_ocr::line_appearance;
use gr_ocr::signal_mask::{self, SignalVerdict};
use gr_ocr::DetectedCrop;
use image::{DynamicImage, Rgba, RgbaImage};
use serde::Deserialize;

mod editor_encoding;

#[derive(Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Floor,
    Ceiling,
    HeightMin,
    HeightMax,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    kind: Kind,
    size: u32,
    /// What the author typed.
    typed: u32,
    /// Parsed as `f32`, exactly as `preset.json` is.
    share: f32,
    /// What the editor shows and the runtime must apply.
    px: u32,
}

/// Mirrors `EXACT_PX_LIMIT` in `pixel-share.ts`: below it a typed count is
/// stored exactly.
const EXACT_PX_LIMIT: u32 = 1 << 22;

/// Mask images are built only up to this many pixels; larger ROIs are checked
/// through the same `floor_pixels`/`ceiling_pixels` the gate calls.
const MAX_IMAGE_PIXELS: u32 = 600_000;

const WHITE: [u8; 3] = [255, 255, 255];

fn white_signal() -> SubtitleSignal {
    SubtitleSignal::new(WHITE, 0)
}

fn load() -> Vec<Case> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pixel_share_vectors.json");
    let text = fs::read_to_string(path).expect("pixel share vectors are checked in");
    let vectors: Vectors = serde_json::from_str(&text).expect("pixel share vectors parse");
    assert!(
        vectors.cases.len() > 100,
        "the vector file must cover many sizes"
    );
    vectors.cases
}

/// A one-row ROI of `size` pixels whose first `white` pixels are white.
fn row_with_white(size: u32, white: u32) -> DynamicImage {
    let mut img = RgbaImage::from_pixel(size, 1, Rgba([0, 0, 0, 255]));
    for x in 0..white.min(size) {
        img.put_pixel(x, 0, Rgba([255, 255, 255, 255]));
    }
    DynamicImage::ImageRgba8(img)
}

fn floor_config(share: f32) -> SubtitleDetectionConfig {
    SubtitleDetectionConfig {
        signals: vec![white_signal()],
        combinator: SignalCombinator::Any,
        min_ratio: Some(share),
        ..SubtitleDetectionConfig::default()
    }
}

fn ceiling_config(share: f32) -> SubtitleDetectionConfig {
    let mut signal = white_signal();
    signal.max_ratio = Some(share);
    SubtitleDetectionConfig {
        signals: vec![signal],
        combinator: SignalCombinator::Any,
        min_ratio: Some(0.0),
        ..SubtitleDetectionConfig::default()
    }
}

fn check_floor(case: &Case) {
    let name = &case.name;
    let cfg = floor_config(case.share);
    cfg.validate()
        .unwrap_or_else(|e| panic!("{name}: the editor wrote an invalid floor: {e:?}"));
    assert_eq!(cfg.floor_pixels(case.size), case.px, "{name}: mask floor");
    let term = MaskTerm {
        signals: vec![0],
        min_ratio: case.share,
        max_ratio: None,
    };
    assert_eq!(
        term.floor_pixels(case.size),
        case.px,
        "{name}: variant term floor"
    );

    if case.size <= MAX_IMAGE_PIXELS {
        let exact = row_with_white(case.size, case.px);
        assert!(
            signal_mask::passes_fast(&exact, &cfg),
            "{name}: exactly {} px must pass the gate",
            case.px
        );
        if case.px > 0 {
            let short = row_with_white(case.size, case.px - 1);
            assert_eq!(
                signal_mask::evaluate(&short, &cfg).verdict,
                SignalVerdict::BelowFloor,
                "{name}: one pixel short of {} must not pass",
                case.px
            );
        }
    }
}

fn check_ceiling(case: &Case) {
    let name = &case.name;
    let cfg = ceiling_config(case.share);
    cfg.validate()
        .unwrap_or_else(|e| panic!("{name}: the editor wrote an invalid ceiling: {e:?}"));
    assert_eq!(
        SubtitleDetectionConfig::ceiling_pixels(&cfg.signals[0], case.size),
        Some(case.px),
        "{name}: colour ceiling"
    );
    let term = MaskTerm {
        signals: vec![0],
        min_ratio: 0.0,
        max_ratio: Some(case.share),
    };
    assert_eq!(
        term.ceiling_pixels(case.size),
        Some(case.px),
        "{name}: variant term ceiling"
    );

    if case.size <= MAX_IMAGE_PIXELS {
        let exact = row_with_white(case.size, case.px);
        assert!(
            signal_mask::passes_fast(&exact, &cfg),
            "{name}: exactly {} px must stay under the ceiling",
            case.px
        );
        if case.px < case.size {
            let over = row_with_white(case.size, case.px + 1);
            assert_eq!(
                signal_mask::evaluate(&over, &cfg).verdict,
                SignalVerdict::AboveCeiling { signal: 0 },
                "{name}: one pixel over {} must be refused",
                case.px
            );
        }
    }
}

/// Keeps or drops one box `line_height` px tall in a 4-px-wide ROI `size` tall.
fn height_kept(size: u32, line_height: u32, range: LineHeightRange) -> bool {
    let raw = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, size, Rgba([0, 0, 0, 255])));
    let rule = LineAppearance {
        height: Some(range),
        ..LineAppearance::default()
    };
    let crop = DetectedCrop {
        image: DynamicImage::new_rgba8(1, 1),
        bbox: [0.0, 0.0, 4.0, f64::from(line_height)],
    };
    let split = line_appearance::split_by_appearance(&raw, 4, size, vec![crop], &rule);
    split.kept.len() == 1
}

fn check_height(case: &Case, is_min: bool) {
    let name = &case.name;
    let range = if is_min {
        LineHeightRange {
            min_ratio: case.share,
            max_ratio: 1.0,
        }
    } else {
        LineHeightRange {
            min_ratio: 0.0,
            max_ratio: case.share,
        }
    };
    let rule = LineAppearance {
        height: Some(range),
        ..LineAppearance::default()
    };
    rule.validate()
        .unwrap_or_else(|e| panic!("{name}: the editor wrote an invalid height: {e:?}"));
    // A zero-height box never maps to a region, so 0 px is checked through 1.
    if case.px > 0 {
        assert!(
            height_kept(case.size, case.px, range),
            "{name}: a line exactly {} px tall must be kept",
            case.px
        );
    }
    if is_min && case.px > 1 {
        assert!(
            !height_kept(case.size, case.px - 1, range),
            "{name}: a line {} px tall is under the minimum",
            case.px - 1
        );
    }
    if !is_min && case.px < case.size {
        assert!(
            !height_kept(case.size, case.px + 1, range),
            "{name}: a line {} px tall is over the maximum",
            case.px + 1
        );
    }
}

#[test]
fn every_editor_share_means_exactly_its_pixels_to_the_runtime() {
    for case in load() {
        if case.typed < EXACT_PX_LIMIT {
            // The Rust replica other tests author thresholds with must agree
            // with the editor's encoder.
            let replica = match case.kind {
                Kind::Floor | Kind::HeightMin => {
                    editor_encoding::floor_share(case.typed, case.size)
                }
                Kind::Ceiling | Kind::HeightMax => {
                    editor_encoding::ceiling_share(case.typed, case.size)
                }
            };
            assert_eq!(
                replica, case.share,
                "{}: the Rust replica of the encoder",
                case.name
            );
            assert_eq!(
                case.px, case.typed,
                "{}: a count below 2^22 must be stored exactly as typed",
                case.name
            );
        } else {
            assert!(
                case.px.abs_diff(case.typed) <= 2,
                "{}: above 2^22 the stored count may only be the nearest expressible one",
                case.name
            );
        }
        match case.kind {
            Kind::Floor => check_floor(&case),
            Kind::Ceiling => check_ceiling(&case),
            Kind::HeightMin => check_height(&case, true),
            Kind::HeightMax => check_height(&case, false),
        }
    }
}
