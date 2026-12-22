//! Variants: any of several AND-ed term sets, each term with its own floor
//! and optional ceiling.

use gr_core::{MaskTerm, MaskVariant, SubtitleDetectionConfig, SubtitleSignal};
use image::{DynamicImage, Rgba, RgbaImage};

use super::{evaluate, passes_fast, SignalVerdict};

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const ORANGE: [u8; 3] = [255, 150, 0];
const SKY: [u8; 3] = [90, 140, 200];

/// A 10×10 ROI filled from the top-left with `(colour, count)` runs; the
/// rest is sky.
fn frame(runs: &[([u8; 3], u32)]) -> DynamicImage {
    let mut img = RgbaImage::from_pixel(10, 10, Rgba([SKY[0], SKY[1], SKY[2], 255]));
    let mut i = 0;
    for (color, count) in runs {
        for _ in 0..*count {
            img.put_pixel(i % 10, i / 10, Rgba([color[0], color[1], color[2], 255]));
            i += 1;
        }
    }
    DynamicImage::ImageRgba8(img)
}

fn term(signals: &[u8], min_ratio: f32, max_ratio: Option<f32>) -> MaskTerm {
    MaskTerm {
        signals: signals.to_vec(),
        min_ratio,
        max_ratio,
    }
}

/// Signals: 0 black box, 1 white text, 2 orange text.
fn box_and_text(variants: Vec<MaskVariant>) -> SubtitleDetectionConfig {
    SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new(BLACK, 10),
            SubtitleSignal::new(WHITE, 10),
            SubtitleSignal::new(ORANGE, 20),
        ],
        min_signal_pixels: 2,
        variants,
        ..SubtitleDetectionConfig::default()
    }
}

fn white_or_orange_on_black() -> SubtitleDetectionConfig {
    box_and_text(vec![
        MaskVariant {
            terms: vec![term(&[0], 0.25, None), term(&[1], 0.03, Some(0.25))],
        },
        MaskVariant {
            terms: vec![term(&[0], 0.25, None), term(&[2], 0.03, Some(0.25))],
        },
    ])
}

#[test]
fn either_text_style_on_the_box_passes_and_nothing_else_does() {
    let cfg = white_or_orange_on_black();
    assert!(cfg.validate().is_ok());
    let pass = [
        frame(&[(BLACK, 40), (WHITE, 5)]),
        frame(&[(BLACK, 40), (ORANGE, 5)]),
    ];
    for img in &pass {
        assert!(passes_fast(img, &cfg));
        assert_eq!(evaluate(img, &cfg).verdict, SignalVerdict::Pass);
    }
    let reject = [
        // Text without the box.
        frame(&[(WHITE, 5), (ORANGE, 5)]),
        // The box alone.
        frame(&[(BLACK, 60)]),
        // Too little box: the box floor is its own (25%), not the text's.
        frame(&[(BLACK, 20), (WHITE, 5)]),
        // A white menu: the text term is over its ceiling.
        frame(&[(BLACK, 30), (WHITE, 40)]),
    ];
    for img in &reject {
        assert!(!passes_fast(img, &cfg));
        assert_eq!(evaluate(img, &cfg).verdict, SignalVerdict::NoVariant);
    }
}

#[test]
fn evaluation_reports_every_term() {
    let cfg = white_or_orange_on_black();
    let evaluation = evaluate(&frame(&[(BLACK, 40), (ORANGE, 2)]), &cfg);
    assert_eq!(evaluation.variants.len(), 2);
    let counts: Vec<Vec<(u32, u32, Option<u32>)>> = evaluation
        .variants
        .iter()
        .map(|v| {
            v.terms
                .iter()
                .map(|t| (t.count, t.floor, t.ceiling))
                .collect()
        })
        .collect();
    assert_eq!(
        counts,
        vec![
            vec![(40, 25, None), (0, 3, Some(25))],
            vec![(40, 25, None), (2, 3, Some(25))],
        ]
    );
    assert!(!evaluation.variants[1].holds());
}

#[test]
fn a_term_with_several_signals_counts_their_union() {
    let cfg = box_and_text(vec![MaskVariant {
        terms: vec![term(&[1, 2], 0.04, None)],
    }]);
    // 2 white + 2 orange = 4 px of "white or orange text".
    let img = frame(&[(WHITE, 2), (ORANGE, 2)]);
    assert!(passes_fast(&img, &cfg));
    assert_eq!(evaluate(&img, &cfg).variants[0].terms[0].count, 4);
}

#[test]
fn per_signal_ceilings_and_exclusions_still_apply() {
    let mut cfg = white_or_orange_on_black();
    cfg.signals[0].max_ratio = Some(0.5);
    let img = frame(&[(BLACK, 60), (WHITE, 5)]);
    assert!(!passes_fast(&img, &cfg));
    assert_eq!(
        evaluate(&img, &cfg).verdict,
        SignalVerdict::AboveCeiling { signal: 0 }
    );

    let mut cfg = white_or_orange_on_black();
    cfg.exclude = vec![SubtitleSignal::new(WHITE, 0)];
    assert!(!passes_fast(&frame(&[(BLACK, 40), (WHITE, 5)]), &cfg));
}

/// The early exits must never change the verdict.
#[test]
fn passes_fast_agrees_with_evaluate_for_variants() {
    let configs = [
        white_or_orange_on_black(),
        box_and_text(vec![MaskVariant {
            terms: vec![term(&[1, 2], 0.0, Some(0.1))],
        }]),
        box_and_text(vec![
            MaskVariant {
                terms: vec![term(&[0], 0.1, Some(0.5))],
            },
            MaskVariant {
                terms: vec![term(&[1], 0.05, None), term(&[2], 0.01, None)],
            },
        ]),
    ];
    let mut images = Vec::new();
    for black in [0, 10, 25, 40, 60, 100] {
        for white in [0, 2, 5, 30] {
            for orange in [0, 1, 5] {
                if black + white + orange <= 100 {
                    images.push(frame(&[(BLACK, black), (WHITE, white), (ORANGE, orange)]));
                }
            }
        }
    }
    for cfg in &configs {
        for img in &images {
            assert_eq!(
                passes_fast(img, cfg),
                evaluate(img, cfg).verdict.is_pass(),
                "{cfg:?}"
            );
        }
    }
}
