use super::*;
use crate::frame_diff::profile_at;
use gr_core::SubtitleSignal;
use image::{Rgba, RgbaImage};

fn for_each_real_crop(mut check: impl FnMut(&str, u32, &DynamicImage, &SubtitleDetectionConfig)) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks");
    for game in ["gta3de", "metro-exodus"] {
        let dir = root.join(game);
        let preset: gr_core::Preset =
            serde_json::from_slice(&std::fs::read(dir.join("preset.json")).unwrap()).unwrap();
        let roi = &preset.rois[0];
        let cfg = roi.signal_detection.as_ref().unwrap();
        for n in 1..=2 {
            let img = image::open(dir.join(format!("{n}.png"))).unwrap();
            let rect = roi.spec().to_pixels(img.width(), img.height());
            let crop = img.crop_imm(rect.x as u32, rect.y as u32, rect.width, rect.height);
            check(game, n, &DynamicImage::ImageRgba8(crop.into_rgba8()), cfg);
        }
    }
}

#[test]
fn real_rgba_profiles_match_the_generic_rule_exactly() {
    for_each_real_crop(|game, n, img, cfg| {
        let rule = InkRule::Signal(cfg.clone());
        let region = Region::whole(img.width(), img.height());
        assert_eq!(
            measure(img, cfg),
            profile_at(img, &rule, region),
            "{game} #{n}"
        );
    });
}

#[test]
#[ignore = "release timing diagnostic for the live signal and hold checks"]
fn benchmark_signal_checks() {
    use std::hint::black_box;
    use std::time::Instant;

    fn median_us<T>(mut work: impl FnMut() -> T) -> f64 {
        let mut samples = [0.0; 11];
        for sample in &mut samples {
            let started = Instant::now();
            for _ in 0..30 {
                black_box(work());
            }
            *sample = started.elapsed().as_secs_f64() * 1e6 / 30.0;
        }
        samples.sort_by(f64::total_cmp);
        samples[5]
    }

    for_each_real_crop(|game, n, img, cfg| {
        let rule = InkRule::Signal(cfg.clone());
        let region = Region::whole(img.width(), img.height());
        let generic = median_us(|| profile_at(black_box(img), black_box(&rule), region));
        let fast = median_us(|| measure(black_box(img), black_box(cfg)));
        let mask = median_us(|| crate::signal_mask::passes_fast(black_box(img), black_box(cfg)));
        println!("{game} #{n} (us) generic {generic:.1} optimized {fast:.1} mask {mask:.1}");
    });
}

fn config() -> SubtitleDetectionConfig {
    SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([110, 125, 235], 7)],
        ..SubtitleDetectionConfig::default()
    }
}

fn frame(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_fn(width, height, |x, y| {
        let d = ((x * 29 + y * 17) % 17) as u8;
        Rgba([102 + d, 132, 228, (x ^ y) as u8])
    }))
}

#[test]
fn every_bucket_matches_the_generic_rule_including_partial_rows_and_tolerance_edges() {
    let mut extended = config();
    extended.signals[0].tolerance_rgb = Some([2, 7, 7]);
    let mut excluded = config();
    excluded
        .exclude
        .push(SubtitleSignal::new([108, 132, 228], 1));
    let mut multiple = config();
    multiple
        .signals
        .push(SubtitleSignal::new([118, 132, 228], 0));
    for cfg in [config(), extended, excluded, multiple] {
        let rule = InkRule::Signal(cfg.clone());
        for (w, h) in [(1, 1), (31, 11), (64, 64), (257, 99), (1104, 223)] {
            let rgba = frame(w, h);
            for img in [DynamicImage::ImageRgb8(rgba.to_rgb8()), rgba] {
                let expected = profile_at(&img, &rule, Region::whole(w, h));
                let sample = SignalProfile::new(&img, &cfg).unwrap();
                assert_eq!(sample.profile, expected);
                assert_eq!(sample.into_anchor().is_some(), expected.total >= MIN_INK);
            }
        }
    }
}

#[test]
fn a_new_rule_or_size_cannot_reuse_a_previous_profile() {
    let cfg = config();
    let img = frame(71, 72);
    let anchor = SignalProfile::new(&img, &cfg)
        .unwrap()
        .into_anchor()
        .unwrap();
    let mut changed = cfg.clone();
    changed.signals[0].tolerance += 1;
    assert_eq!(
        SignalProfile::new(&img, &changed).unwrap().compare(&anchor),
        None
    );
    let resized = SignalProfile::new(&frame(72, 71), &cfg).unwrap();
    assert!(matches!(
        resized.compare(&anchor),
        Some(HoldMatch::Resized { .. })
    ));
    assert!(SignalProfile::new(&frame(0, 10), &cfg).is_none());
}
