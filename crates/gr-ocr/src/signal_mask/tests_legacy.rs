//! The original gate's behaviour, unchanged: these configurations use none of
//! the optional fields, so they must keep their exact counts and verdicts.

use gr_core::{SignalCombinator, SubtitleDetectionConfig, SubtitleSignal};
use image::{DynamicImage, Rgba, RgbaImage};

use super::{count, count_per_signal, passes, passes_fast};

#[test]
fn single_signal_verdict_matches_full_count_at_tolerance_and_floor_boundaries() {
    let pixels = [
        [94, 100, 100, 255],
        [95, 105, 100, 0],
        [100, 100, 106, 255],
        [100, 95, 105, 255],
    ];
    let frame = DynamicImage::ImageRgba8(RgbaImage::from_fn(2, 2, |x, y| {
        Rgba(pixels[(y * 2 + x) as usize])
    }));
    for combinator in [SignalCombinator::Any, SignalCombinator::All] {
        for min_signal_pixels in 0..=4 {
            let cfg = SubtitleDetectionConfig {
                signals: vec![SubtitleSignal::new([100; 3], 5)],
                combinator,
                min_signal_pixels,
                ..SubtitleDetectionConfig::default()
            };
            assert_eq!(count(&frame, &cfg).0, 2);
            assert_eq!(passes_fast(&frame, &cfg), min_signal_pixels <= 2);
        }
    }
}

fn solid(rgb: (u8, u8, u8), w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        w,
        h,
        Rgba([rgb.0, rgb.1, rgb.2, 255]),
    ))
}

#[test]
fn white_signal_matches_white_image() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([255, 255, 255], 5)],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    let (matched, total) = count(&solid((255, 255, 255), 4, 4), &cfg);
    assert_eq!(matched, total);
    assert!(passes(&solid((255, 255, 255), 4, 4), &cfg));
}

#[test]
fn white_signal_rejects_black_image() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([255, 255, 255], 5)],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    let (matched, total) = count(&solid((0, 0, 0), 4, 4), &cfg);
    assert_eq!(matched, 0);
    assert_eq!(total, 16);
    assert!(!passes(&solid((0, 0, 0), 4, 4), &cfg));
}

#[test]
fn any_combinator_unions_signals() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new([255, 0, 0], 0),
            SubtitleSignal::new([0, 0, 255], 0),
        ],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    let mut img = RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255]));
    img.put_pixel(1, 1, Rgba([0, 0, 255, 255]));
    let (matched, _) = count(&DynamicImage::ImageRgba8(img), &cfg);
    assert_eq!(matched, 4);
}

#[test]
fn all_combinator_requires_every_signal_to_independently_clear_the_floor() {
    // Half the frame is dark background, half is light subtitle text —
    // the two colours never coincide on the same pixel, but each region
    // should independently count toward its own signal.
    let cfg = SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new([30, 30, 30], 5),
            SubtitleSignal::new([220, 220, 220], 5),
        ],
        combinator: SignalCombinator::All,
        min_signal_pixels: 2,
        ..SubtitleDetectionConfig::default()
    };
    let mut img = RgbaImage::from_pixel(2, 2, Rgba([30, 30, 30, 255]));
    img.put_pixel(0, 0, Rgba([220, 220, 220, 255]));
    img.put_pixel(1, 0, Rgba([220, 220, 220, 255]));
    // 2 dark pixels, 2 light pixels: both signals clear the floor of 2.
    let (matched, _) = count(&DynamicImage::ImageRgba8(img.clone()), &cfg);
    assert_eq!(matched, 2);
    assert!(passes(&DynamicImage::ImageRgba8(img), &cfg));
}

#[test]
fn all_combinator_fails_when_one_signal_is_absent() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new([255, 0, 0], 0),
            SubtitleSignal::new([0, 0, 255], 0),
        ],
        combinator: SignalCombinator::All,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    // Pure red: only the first signal has any matching pixels, so the
    // bottleneck (blue) count is 0 and the gate must not pass.
    let (matched, _) = count(&solid((255, 0, 0), 2, 2), &cfg);
    assert_eq!(matched, 0);
    assert!(!passes(&solid((255, 0, 0), 2, 2), &cfg));
}

#[test]
fn tolerance_window_is_inclusive() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([100, 100, 100], 10)],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    // 110 is within ±10 of 100.
    let (matched, _) = count(&solid((110, 110, 110), 2, 2), &cfg);
    assert_eq!(matched, 4);
}

#[test]
fn empty_signals_skip_pixel_loop() {
    let cfg = SubtitleDetectionConfig::default();
    let (matched, total) = count(&solid((255, 255, 255), 2, 2), &cfg);
    assert_eq!(matched, 0);
    assert_eq!(total, 4);
}

#[test]
fn count_per_signal_returns_one_entry_per_signal_in_order() {
    let cfg = SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new([255, 0, 0], 0),
            SubtitleSignal::new([0, 255, 0], 0),
            SubtitleSignal::new([0, 0, 255], 0),
        ],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 1,
        ..SubtitleDetectionConfig::default()
    };
    let mut img = RgbaImage::from_pixel(3, 1, Rgba([0, 0, 0, 255]));
    img.put_pixel(0, 0, Rgba([0, 0, 255, 255]));
    img.put_pixel(2, 0, Rgba([255, 0, 0, 255]));
    let counts = count_per_signal(&DynamicImage::ImageRgba8(img), &cfg);
    assert_eq!(counts, vec![1, 0, 1]);
}

#[test]
fn count_per_signal_matches_single_signal_count() {
    // Per-signal count for a single-signal config must equal what `count`
    // returns for that same config.
    let make = |color: [u8; 3]| SubtitleSignal::new(color, 5);
    let mut img = RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255]));
    img.put_pixel(0, 0, Rgba([0, 255, 0, 255]));
    let img = DynamicImage::ImageRgba8(img);

    let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 128, 128]];
    for color in colors {
        let cfg_single = SubtitleDetectionConfig {
            signals: vec![make(color)],
            combinator: SignalCombinator::Any,
            min_signal_pixels: 1,
            ..SubtitleDetectionConfig::default()
        };
        let cfg_multi = SubtitleDetectionConfig {
            signals: colors.iter().map(|c| make(*c)).collect(),
            combinator: SignalCombinator::Any,
            min_signal_pixels: 1,
            ..SubtitleDetectionConfig::default()
        };
        let (matched, _) = count(&img, &cfg_single);
        let counts = count_per_signal(&img, &cfg_multi);
        let idx = cfg_multi
            .signals
            .iter()
            .position(|s| s.color == color)
            .unwrap();
        assert_eq!(counts[idx], matched, "mismatch for color {color:?}");
    }
}

/// The short-circuiting gate must agree with the exhaustive count on every
/// combination of combinator, signal set, floor, and pixel content — it is
/// the only thing standing between "cheaper" and "drops subtitles".
#[test]
fn passes_fast_agrees_with_count_across_combinators_and_floors() {
    let red = SubtitleSignal::new([255, 0, 0], 0);
    let blue = SubtitleSignal::new([0, 0, 255], 0);
    let grey = SubtitleSignal::new([128, 128, 128], 10);

    // 8x8 canvas: 20 red pixels, 12 blue, the rest black (matching neither).
    let mut img = RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 255]));
    for i in 0..20u32 {
        img.put_pixel(i % 8, i / 8, Rgba([255, 0, 0, 255]));
    }
    for i in 0..12u32 {
        img.put_pixel(i % 8, 4 + i / 8, Rgba([0, 0, 255, 255]));
    }
    let img = DynamicImage::ImageRgba8(img);

    let signal_sets = [
        vec![red.clone()],
        vec![blue.clone()],
        vec![grey.clone()],
        vec![red.clone(), blue.clone()],
        vec![red.clone(), grey.clone()],
        vec![red, blue, grey],
    ];
    for signals in signal_sets {
        for combinator in [SignalCombinator::Any, SignalCombinator::All] {
            // Floors on both sides of every count present in the canvas,
            // including 0 and an unreachable one.
            for min_signal_pixels in [0, 1, 11, 12, 13, 19, 20, 21, 32, 33, 64, 65] {
                let cfg = SubtitleDetectionConfig {
                    signals: signals.clone(),
                    combinator,
                    min_signal_pixels,
                    ..SubtitleDetectionConfig::default()
                };
                let (matched, _) = count(&img, &cfg);
                assert_eq!(
                    passes_fast(&img, &cfg),
                    matched >= min_signal_pixels,
                    "combinator={combinator:?} floor={min_signal_pixels} signals={:?}",
                    cfg.signals
                );
            }
        }
    }
}

#[test]
fn passes_fast_matches_count_for_no_signals() {
    // `count` reports zero matches for an empty signal set, so only a zero
    // floor can pass — the fast path must not accidentally admit the frame.
    for min_signal_pixels in [0, 1] {
        let cfg = SubtitleDetectionConfig {
            min_signal_pixels,
            ..SubtitleDetectionConfig::default()
        };
        let img = solid((255, 255, 255), 4, 4);
        let (matched, _) = count(&img, &cfg);
        assert_eq!(passes_fast(&img, &cfg), matched >= min_signal_pixels);
    }
}

#[test]
fn passes_fast_handles_non_rgba_sources() {
    // Preview and pipeline paths can hand the gate a converted image.
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([255, 255, 255], 5)],
        combinator: SignalCombinator::Any,
        min_signal_pixels: 4,
        ..SubtitleDetectionConfig::default()
    };
    let luma = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 4, image::Luma([255])));
    assert!(passes_fast(&luma, &cfg));
    assert_eq!(passes_fast(&luma, &cfg), passes(&luma, &cfg));
}

#[test]
fn count_per_signal_returns_empty_for_no_signals() {
    let cfg = SubtitleDetectionConfig::default();
    let counts = count_per_signal(&solid((255, 255, 255), 2, 2), &cfg);
    assert!(counts.is_empty());
}

#[test]
fn count_per_signal_all_combinator_min_equals_count() {
    // Under `All`, the legacy `count` returns the min of the per-signal
    // counts (the bottleneck signal).
    let cfg = SubtitleDetectionConfig {
        signals: vec![
            SubtitleSignal::new([30, 30, 30], 5),
            SubtitleSignal::new([220, 220, 220], 5),
        ],
        combinator: SignalCombinator::All,
        min_signal_pixels: 2,
        ..SubtitleDetectionConfig::default()
    };
    let mut img = RgbaImage::from_pixel(2, 2, Rgba([30, 30, 30, 255]));
    img.put_pixel(0, 0, Rgba([220, 220, 220, 255]));
    img.put_pixel(1, 0, Rgba([220, 220, 220, 255]));
    let (matched, _) = count(&DynamicImage::ImageRgba8(img.clone()), &cfg);
    let counts = count_per_signal(&DynamicImage::ImageRgba8(img), &cfg);
    assert_eq!(matched, counts.iter().min().copied().unwrap_or(0));
}
