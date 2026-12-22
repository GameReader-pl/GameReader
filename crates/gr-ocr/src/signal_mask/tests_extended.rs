//! Ratio floors, per-signal ceilings and exclusions.

use gr_core::{SignalCombinator, SubtitleDetectionConfig, SubtitleSignal};
use image::{DynamicImage, Rgba, RgbaImage};

use super::{count, count_per_signal, evaluate, is_ink, passes_fast, SignalVerdict};

const WHITE: [u8; 3] = [255, 255, 255];
const GREY: [u8; 3] = [200, 200, 205];
const DARK: [u8; 3] = [20, 20, 20];

/// `w × h` dark frame with `white` white pixels and `grey` grey pixels,
/// laid out row-major from the top-left.
fn frame(w: u32, h: u32, white: u32, grey: u32) -> DynamicImage {
    let mut img = RgbaImage::from_pixel(w, h, Rgba([DARK[0], DARK[1], DARK[2], 255]));
    for i in 0..white + grey {
        let [r, g, b] = if i < white { WHITE } else { GREY };
        img.put_pixel(i % w, i / w, Rgba([r, g, b, 255]));
    }
    DynamicImage::ImageRgba8(img)
}

fn signal(color: [u8; 3], max_ratio: Option<f32>) -> SubtitleSignal {
    SubtitleSignal {
        max_ratio,
        ..SubtitleSignal::new(color, 4)
    }
}

#[test]
fn ratio_floor_holds_at_any_resolution() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![signal(WHITE, None)],
        min_signal_pixels: 50,
        min_ratio: Some(0.01),
        ..SubtitleDetectionConfig::default()
    };
    // 1% of a 100×100 ROI is 100 px; of a 200×200 ROI, 400 px.
    assert!(passes_fast(&frame(100, 100, 100, 0), &cfg));
    assert!(!passes_fast(&frame(100, 100, 99, 0), &cfg));
    assert!(passes_fast(&frame(200, 200, 400, 0), &cfg));
    assert!(!passes_fast(&frame(200, 200, 100, 0), &cfg));
    assert_eq!(evaluate(&frame(200, 200, 100, 0), &cfg).floor, 400);
}

#[test]
fn a_ceiling_rejects_a_frame_flooded_with_the_subtitle_colour() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![signal(WHITE, Some(0.3))],
        min_signal_pixels: 10,
        ..SubtitleDetectionConfig::default()
    };
    assert!(passes_fast(&frame(10, 10, 30, 0), &cfg));
    assert!(!passes_fast(&frame(10, 10, 31, 0), &cfg));
    assert_eq!(
        evaluate(&frame(10, 10, 31, 0), &cfg).verdict,
        SignalVerdict::AboveCeiling { signal: 0 }
    );
}

#[test]
fn a_background_signal_without_a_ceiling_may_cover_the_roi_under_all() {
    // Dark subtitle box (most of the ROI) + white text capped at 30%.
    let cfg = SubtitleDetectionConfig {
        signals: vec![signal(DARK, None), signal(WHITE, Some(0.3))],
        combinator: SignalCombinator::All,
        min_signal_pixels: 5,
        ..SubtitleDetectionConfig::default()
    };
    assert!(passes_fast(&frame(10, 10, 20, 0), &cfg));
    assert_eq!(
        evaluate(&frame(10, 10, 20, 0), &cfg).verdict,
        SignalVerdict::Pass
    );
    // A white scene: text signal floods, background signal vanishes.
    assert!(!passes_fast(&frame(10, 10, 100, 0), &cfg));
}

#[test]
fn excluded_colours_count_for_no_signal() {
    let wide_white = SubtitleSignal::new(WHITE, 60);
    let cfg = SubtitleDetectionConfig {
        signals: vec![wide_white.clone()],
        min_signal_pixels: 20,
        exclude: vec![SubtitleSignal::new(GREY, 6)],
        ..SubtitleDetectionConfig::default()
    };
    let img = frame(10, 10, 10, 15);
    // Without the exclusion the grey sky lifts the count over the floor.
    let without = SubtitleDetectionConfig {
        exclude: Vec::new(),
        ..cfg.clone()
    };
    assert!(passes_fast(&img, &without));
    assert!(!passes_fast(&img, &cfg));
    let evaluation = evaluate(&img, &cfg);
    assert_eq!(evaluation.per_signal, vec![10]);
    assert_eq!(evaluation.excluded, 15);
    assert_eq!(evaluation.verdict, SignalVerdict::BelowFloor);
    assert_eq!(count(&img, &cfg), (10, 100));
    assert_eq!(count_per_signal(&img, &cfg), vec![10]);
}

#[test]
fn hold_ink_respects_exclusions() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new(WHITE, 60)],
        exclude: vec![SubtitleSignal::new(GREY, 6)],
        ..SubtitleDetectionConfig::default()
    };
    assert!(is_ink(&cfg, 255, 255, 255));
    assert!(!is_ink(&cfg, 200, 200, 205));
    assert!(!is_ink(&cfg, 20, 20, 20));
}

/// The short-circuiting gate must agree with the full evaluation for every
/// mix of floor kind, ceiling, exclusion and combinator — it is the only thing
/// standing between "cheaper" and "drops subtitles".
#[test]
fn passes_fast_agrees_with_evaluate() {
    let images = [
        frame(8, 8, 0, 0),
        frame(8, 8, 5, 0),
        frame(8, 8, 20, 10),
        frame(8, 8, 40, 20),
        frame(8, 8, 64, 0),
    ];
    let signal_sets = [
        vec![],
        vec![signal(WHITE, None)],
        vec![signal(WHITE, Some(0.25))],
        vec![signal(DARK, None), signal(WHITE, Some(0.5))],
        vec![signal(GREY, Some(0.2)), signal(WHITE, None)],
    ];
    let excludes = [vec![], vec![SubtitleSignal::new(GREY, 6)]];
    let floors = [
        (0, None),
        (1, None),
        (10, None),
        (30, None),
        (0, Some(0.0)),
        (0, Some(0.1)),
        (0, Some(0.5)),
        (0, Some(1.0)),
    ];
    for signals in &signal_sets {
        for exclude in &excludes {
            for combinator in [SignalCombinator::Any, SignalCombinator::All] {
                for (min_signal_pixels, min_ratio) in floors {
                    let cfg = SubtitleDetectionConfig {
                        signals: signals.clone(),
                        combinator,
                        min_signal_pixels,
                        min_ratio,
                        exclude: exclude.clone(),
                        variants: Vec::new(),
                    };
                    for img in &images {
                        assert_eq!(
                            passes_fast(img, &cfg),
                            evaluate(img, &cfg).verdict.is_pass(),
                            "{cfg:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A legacy configuration gets the same counts and verdict from the full
/// evaluation as from the original code path.
#[test]
fn evaluate_matches_the_legacy_gate_for_legacy_configs() {
    let img = frame(8, 8, 20, 10);
    for combinator in [SignalCombinator::Any, SignalCombinator::All] {
        for min_signal_pixels in [0, 1, 10, 20, 21, 30, 31] {
            let cfg = SubtitleDetectionConfig {
                signals: vec![signal(WHITE, None), signal(GREY, None)],
                combinator,
                min_signal_pixels,
                ..SubtitleDetectionConfig::default()
            };
            assert!(cfg.is_legacy());
            let evaluation = evaluate(&img, &cfg);
            assert_eq!(evaluation.per_signal, count_per_signal(&img, &cfg));
            assert_eq!(evaluation.verdict.is_pass(), passes_fast(&img, &cfg));
        }
    }
}

/// A white flat patch in the top-left and a white glyph with a dark outline
/// lower down: only the outlined glyph counts under the outline rule.
fn sky_and_outlined_text() -> DynamicImage {
    let mut img = RgbaImage::from_pixel(20, 10, Rgba([120, 140, 160, 255]));
    for y in 0..3 {
        for x in 0..20 {
            img.put_pixel(x, y, Rgba([WHITE[0], WHITE[1], WHITE[2], 255]));
        }
    }
    for x in 4..12 {
        img.put_pixel(x, 6, Rgba([DARK[0], DARK[1], DARK[2], 255]));
        img.put_pixel(x, 7, Rgba([WHITE[0], WHITE[1], WHITE[2], 255]));
        img.put_pixel(x, 8, Rgba([DARK[0], DARK[1], DARK[2], 255]));
    }
    DynamicImage::ImageRgba8(img)
}

#[test]
fn an_outline_rule_ignores_flat_patches_of_the_text_colour() {
    let outlined = SubtitleSignal {
        outline: Some(gr_core::OutlineRule {
            color: None,
            tolerance: 0,
            min_contrast: 120,
            radius: 1,
        }),
        ..SubtitleSignal::new(WHITE, 4)
    };
    let cfg = SubtitleDetectionConfig {
        signals: vec![outlined],
        min_signal_pixels: 9,
        ..SubtitleDetectionConfig::default()
    };
    let img = sky_and_outlined_text();
    let eval = evaluate(&img, &cfg);
    // The 60-pixel sky has no dark neighbour; the 8 glyph pixels all do.
    assert_eq!(eval.per_signal, vec![8]);
    assert_eq!(eval.verdict, SignalVerdict::BelowFloor);
    assert!(!passes_fast(&img, &cfg));
    let lower = SubtitleDetectionConfig {
        min_signal_pixels: 8,
        ..cfg
    };
    assert!(passes_fast(&img, &lower));
    assert_eq!(evaluate(&img, &lower).verdict, SignalVerdict::Pass);
}

#[test]
fn colour_models_reach_the_gate_and_the_hold_ink_test() {
    let rgb = SubtitleSignal {
        tolerance_rgb: Some([0, 0, 60]),
        ..SubtitleSignal::new(WHITE, 0)
    };
    let cfg = SubtitleDetectionConfig {
        signals: vec![rgb],
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    assert!(!cfg.is_legacy());
    assert!(is_ink(&cfg, 255, 255, 200));
    assert!(!is_ink(&cfg, 254, 255, 255));
    let hsv = SubtitleSignal {
        hsv: Some(gr_core::HsvTolerance {
            hue: 8,
            saturation: 80,
            value: 150,
        }),
        ..SubtitleSignal::new([204, 73, 47], 0)
    };
    let red = SubtitleDetectionConfig {
        signals: vec![hsv],
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    let dark_red = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([90, 30, 20, 255])));
    assert!(passes_fast(&dark_red, &red));
    assert_eq!(evaluate(&dark_red, &red).per_signal, vec![16]);
}
