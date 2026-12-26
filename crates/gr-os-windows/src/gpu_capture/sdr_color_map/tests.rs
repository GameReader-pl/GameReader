use gr_core::RoiPreset;
use gr_ocr::signal_mask;
use image::{DynamicImage, Rgba, RgbaImage};

use super::super::tonemap::{HdrInfo, HdrToSdrLut};
use super::*;

const PEAK_NITS: f32 = 1_499.0;

fn shoulder(sdr_white: f32) -> Shoulder {
    Shoulder::for_display(sdr_white, PEAK_NITS)
}

fn colors(sdr_white: f32) -> SdrColors {
    HdrToSdrLut::new(HdrInfo {
        sdr_white_nits: sdr_white,
        peak_nits: PEAK_NITS,
    })
    .sdr_colors()
}

/// The gate of the published Phantom Blade Zero pack, authored in SDR.
fn phantom_blade_roi() -> RoiPreset {
    serde_json::from_value(serde_json::json!({
        "name": "napisy",
        "rect": { "x": 0.24, "y": 0.76, "width": 0.52, "height": 0.21 },
        "signal_detection": {
            "signals": [{ "color": [252, 254, 253], "tolerance": 15 }],
            "combinator": "any",
            "min_signal_pixels": 32,
        },
    }))
    .expect("valid ROI preset")
}

/// A dark tone-mapped crop with a block of `nits`-bright white in it.
fn capture_with_text(nits: f32, sdr_white: f32) -> DynamicImage {
    let ink = encode(nits / sdr_white, shoulder(sdr_white));
    let mut image = RgbaImage::from_pixel(64, 32, Rgba([12, 12, 12, 255]));
    for y in 8..16 {
        for x in 8..24 {
            image.put_pixel(x, y, Rgba([ink, ink, ink, 255]));
        }
    }
    DynamicImage::ImageRgba8(image)
}

#[test]
fn sdr_content_gets_its_own_codes_back() {
    for sdr_white in [80.0, 240.0, 480.0] {
        let curve = shoulder(sdr_white);
        let map = color_map(sdr_white, sdr_white, curve);
        for code in 0..=u8::MAX {
            let mapped = encode(srgb_eotf(f32::from(code) / 255.0), curve);
            let back = map.map(mapped);
            // The curve leaves codes up to its knee alone and squeezes the
            // rest, so only those near white lose precision.
            let allowed = if code <= 204 { 0 } else { 3 };
            assert!(
                back.abs_diff(code) <= allowed,
                "SDR code {code} came back as {back} at {sdr_white} nits"
            );
        }
        assert_eq!(map.map(encode(1.0, curve)), 255, "white must be exact");
    }
}

#[test]
fn white_text_passes_an_sdr_authored_gate_at_any_common_paper_white() {
    let roi = phantom_blade_roi();
    let gate = roi.signal_detection.as_ref().expect("gate");
    for sdr_white in [80.0, 240.0, 480.0] {
        for nits in [120.0, 160.0, 200.0, 240.0, 300.0, 400.0, 500.0] {
            let crop = capture_with_text(nits, sdr_white);
            let found = colors(sdr_white).rule_colors(&crop, &roi).expect("rules");
            assert!(
                signal_mask::passes_fast(&found.image, gate),
                "{nits}-nit text rejected at {sdr_white}-nit SDR white"
            );
        }
    }
}

/// Player report: display at 240-nit SDR white, 1499-nit peak.
#[test]
fn the_tone_mapped_capture_alone_fails_that_gate() {
    let roi = phantom_blade_roi();
    let gate = roi.signal_detection.as_ref().expect("gate");
    for nits in [200.0, 240.0, 300.0] {
        assert!(!signal_mask::passes_fast(
            &capture_with_text(nits, 240.0),
            gate
        ));
    }
}

#[test]
fn a_frame_without_bright_text_still_fails_the_gate() {
    let roi = phantom_blade_roi();
    let gate = roi.signal_detection.as_ref().expect("gate");
    let crop = capture_with_text(60.0, 240.0);
    let found = colors(240.0).rule_colors(&crop, &roi).expect("rules");
    assert!(!signal_mask::passes_fast(&found.image, gate));
}

#[test]
fn coloured_text_keeps_its_hue_at_a_brighter_paper_white() {
    let sdr_white = 240.0;
    let curve = shoulder(sdr_white);
    let map = color_map(300.0, sdr_white, curve);
    // Subtitle yellow (255, 200, 40) drawn by the game at 300 nits.
    for code in [255_u8, 200, 40] {
        let linear = srgb_eotf(f32::from(code) / 255.0) * 300.0 / sdr_white;
        let back = map.map(encode(linear, curve));
        assert!(back.abs_diff(code) <= 3, "{code} came back as {back}");
    }
}
