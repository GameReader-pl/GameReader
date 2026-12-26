use gr_core::SubtitleSignal;
use image::Rgba;

use super::*;

/// Codes from `white` up are SDR white; everything below stays put.
fn map(paper_white_nits: u16, white: u8) -> SdrColorMap {
    SdrColorMap::new(
        paper_white_nits,
        std::array::from_fn(|code| {
            if code >= usize::from(white) {
                255
            } else {
                code as u8
            }
        }),
    )
}

fn colors() -> SdrColors {
    SdrColors::new(map(240, 227), vec![map(200, 221), map(150, 207)])
}

fn grey(level: u8) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        8,
        8,
        Rgba([level, level, level, 255]),
    ))
}

fn white_signal() -> SubtitleDetectionConfig {
    SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([255; 3], 10)],
        min_signal_pixels: 32,
        ..SubtitleDetectionConfig::default()
    }
}

fn roi_with_signal(signal: Option<SubtitleDetectionConfig>) -> RoiPreset {
    let mut roi: RoiPreset = serde_json::from_value(serde_json::json!({
        "name": "napisy",
        "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
    }))
    .unwrap();
    roi.signal_detection = signal;
    roi
}

fn first_red(image: &DynamicImage) -> u8 {
    image.to_rgba8().get_pixel(0, 0).0[0]
}

#[test]
fn sdr_white_is_read_under_the_display_reference() {
    let roi = roi_with_signal(Some(white_signal()));
    let found = colors().rule_colors(&grey(227), &roi).unwrap();
    assert_eq!(
        (found.paper_white_nits, first_red(&found.image)),
        (240, 255)
    );
}

#[test]
fn dimmer_hdr_text_picks_the_first_paper_white_that_fits() {
    let roi = roi_with_signal(Some(white_signal()));
    for (level, nits) in [(221, 200), (207, 150)] {
        let found = colors().rule_colors(&grey(level), &roi).unwrap();
        assert_eq!(found.paper_white_nits, nits, "tone-mapped code {level}");
        assert_eq!(first_red(&found.image), 255);
    }
}

#[test]
fn a_frame_without_the_signal_keeps_the_reference_and_fails_the_gate() {
    let cfg = white_signal();
    let roi = roi_with_signal(Some(cfg.clone()));
    let found = colors().rule_colors(&grey(120), &roi).unwrap();
    assert_eq!(
        (found.paper_white_nits, first_red(&found.image)),
        (240, 120)
    );
    assert!(!crate::signal_mask::passes_fast(&found.image, &cfg));
}

#[test]
fn a_roi_without_colour_rules_needs_no_second_image() {
    assert!(colors()
        .rule_colors(&grey(227), &roi_with_signal(None))
        .is_none());
}
