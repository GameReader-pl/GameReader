//! One preset, authored in pixels on a 1920×1080 screenshot, must make the
//! same decisions at every resolution the player might run:
//!
//! - a frame with a subtitle passes the colour mask and keeps the subtitle
//!   line;
//! - a licence-plate decoy inside the same area is dropped by its height;
//! - a frame without a subtitle (decoy only, or empty) is rejected.
//!
//! Frames are rendered synthetically for two kinds of game: one whose
//! interface grows with the screen, one whose interface keeps its pixel size.
//! Each frame goes through the runtime path: `RoiSpec::to_pixels` → crop →
//! `signal_mask::passes_fast` → `line_appearance::split_by_appearance`, with
//! the renderer's own text boxes standing in for the detector.
//!
//! Each scenario has a negative control: the wrong geometry on the same frames
//! must fail. Without those failures the passing cases would prove nothing.

use gr_core::{LineAppearance, RoiGeometry, RoiPreset, SubtitleDetectionConfig};
use gr_ocr::line_appearance;
use gr_ocr::signal_mask;
use gr_ocr::DetectedCrop;
use image::{DynamicImage, Rgba, RgbaImage};

mod editor_encoding;

use editor_encoding::{ceiling_share, floor_share};

/// Every resolution checked, as `(width, height)`.
const RESOLUTIONS: [(u32, u32); 6] = [
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (3440, 1440),
    (2560, 1080),
];

/// The authoring frame and the area drawn on it: x 384–1536, y 864–1026, so
/// the crop is 1152×162 px.
const REF_W: u32 = 1920;
const REF_H: u32 = 1080;
const REF_ROI_W: u32 = 1152;
const REF_ROI_H: u32 = 162;
const REF_ROI_AREA: u32 = REF_ROI_W * REF_ROI_H;

/// Thresholds as typed in the editor, in pixels of the 1080p crop.
///
/// The mask counts every white pixel in the area: the shortest subtitle (3920
/// px at 1080p) plus the white plate beside it (432 px), 4352 in all. The
/// floor sits at ~83% of that, the way an author tunes it in the screenshot
/// test, and well above the plate alone. The line height range brackets the
/// 28-px subtitle and excludes the 12-px plate.
const FLOOR_PX: u32 = 3600;
const LINE_MIN_PX: u32 = 20;
const LINE_MAX_PX: u32 = 40;

/// Subtitle glyphs at 1080p: 14×28 px cells, 4 px apart.
const GLYPH_W: f64 = 14.0;
const GLYPH_H: f64 = 28.0;
const GLYPH_GAP: f64 = 4.0;
/// Distance from the screen bottom to the subtitle's baseline, at 1080p.
const SUBTITLE_BOTTOM: f64 = 120.0;
/// The shortest subtitle the preset must read: 10 glyphs, 3920 px at 1080p.
const SUBTITLE_GLYPHS: u32 = 10;

const DARK: Rgba<u8> = Rgba([16, 18, 22, 255]);
const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Interface {
    /// The game scales its interface by the smaller axis ratio, centred.
    GrowsWithScreen,
    /// The game draws its interface at 1080p pixel sizes at any resolution.
    FixedSize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Content {
    Subtitle,
    DecoyOnly,
    Empty,
}

/// A rendered frame plus the text boxes a detector would return, in frame
/// pixels: `[left, top, right, bottom]`.
struct Frame {
    image: DynamicImage,
    subtitle_box: Option<[f64; 4]>,
    decoy_box: Option<[f64; 4]>,
}

fn fill(img: &mut RgbaImage, x0: f64, y0: f64, x1: f64, y1: f64) {
    let (x0, y0) = (x0.round().max(0.0) as u32, y0.round().max(0.0) as u32);
    let x1 = (x1.round() as u32).min(img.width());
    let y1 = (y1.round() as u32).min(img.height());
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, WHITE);
        }
    }
}

/// A line of `glyphs` cells of `cell_w × cell_h`, centred on `centre_x`, with
/// its bottom at `bottom`. Returns the line's box.
fn draw_line(
    img: &mut RgbaImage,
    centre_x: f64,
    bottom: f64,
    glyphs: u32,
    cell_w: f64,
    cell_h: f64,
    gap: f64,
) -> [f64; 4] {
    let width = f64::from(glyphs) * cell_w + f64::from(glyphs - 1) * gap;
    let left = (centre_x - width / 2.0).round();
    let top = (bottom - cell_h).round();
    let bottom = top + cell_h.round();
    for i in 0..glyphs {
        let x = left + f64::from(i) * (cell_w + gap).round();
        fill(img, x, top, x + cell_w.round(), bottom);
    }
    let right = left + f64::from(glyphs - 1) * (cell_w + gap).round() + cell_w.round();
    [left, top, right, bottom]
}

fn render(width: u32, height: u32, interface: Interface, content: Content) -> Frame {
    let scale = match interface {
        Interface::GrowsWithScreen => {
            (f64::from(width) / f64::from(REF_W)).min(f64::from(height) / f64::from(REF_H))
        }
        Interface::FixedSize => 1.0,
    };
    let mut img = RgbaImage::from_pixel(width, height, DARK);
    let centre_x = f64::from(width) / 2.0;
    let bottom = f64::from(height) - SUBTITLE_BOTTOM * scale;
    let subtitle_box = (content == Content::Subtitle).then(|| {
        draw_line(
            &mut img,
            centre_x,
            bottom,
            SUBTITLE_GLYPHS,
            GLYPH_W * scale,
            GLYPH_H * scale,
            GLYPH_GAP * scale,
        )
    });
    // A 12-px-tall licence plate left of the subtitle, inside the area.
    let decoy_box = (content != Content::Empty).then(|| {
        draw_line(
            &mut img,
            centre_x - 420.0 * scale,
            bottom - 10.0 * scale,
            6,
            6.0 * scale,
            12.0 * scale,
            2.0 * scale,
        )
    });
    Frame {
        image: DynamicImage::ImageRgba8(img),
        subtitle_box,
        decoy_box,
    }
}

/// The preset as `preset.json` holds it after authoring in pixels at 1080p.
fn preset(geometry_json: &str) -> RoiPreset {
    let json = format!(
        r#"{{
            "name": "subtitles",
            "rect": {{ "x": 0.2, "y": 0.8, "width": 0.6, "height": 0.15 }},
            "geometry": {geometry_json},
            "signal_detection": {{
                "signals": [{{ "color": [255, 255, 255], "tolerance": 8 }}],
                "combinator": "any",
                "min_signal_pixels": {FLOOR_PX},
                "min_ratio": {floor}
            }},
            "line_appearance": {{
                "height": {{ "min_ratio": {min}, "max_ratio": {max} }}
            }}
        }}"#,
        floor = floor_share(FLOOR_PX, REF_ROI_AREA),
        min = floor_share(LINE_MIN_PX, REF_ROI_H),
        max = ceiling_share(LINE_MAX_PX, REF_ROI_H),
    );
    let roi: RoiPreset = serde_json::from_str(&json).expect("the fixture preset parses");
    roi.validate().expect("the fixture preset is valid");
    roi
}

const ANCHORED: &str = r#"{ "mode": "anchored", "reference": { "width": 1920, "height": 1080 },
    "anchor": "bottom_center" }"#;
const ANCHORED_FIXED: &str = r#"{ "mode": "anchored", "reference": { "width": 1920, "height": 1080 },
    "anchor": "bottom_center", "ui_scale": "fixed" }"#;
const STRETCH: &str = r#"{ "mode": "stretch" }"#;

/// What the runtime decided about one frame.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    /// The colour mask let the frame through to detection.
    mask_passed: bool,
    /// The subtitle line survived the appearance check.
    subtitle_kept: bool,
    /// The decoy survived the appearance check.
    decoy_kept: bool,
}

fn run(roi: &RoiPreset, frame: &Frame) -> Outcome {
    let (w, h) = (frame.image.width(), frame.image.height());
    let px = roi.spec().to_pixels(w, h);
    let (x, y) = (px.x.max(0) as u32, px.y.max(0) as u32);
    let crop = frame.image.crop_imm(x, y, px.width, px.height);
    let cfg: &SubtitleDetectionConfig = roi
        .signal_detection
        .as_ref()
        .expect("the preset has a mask");
    let mask_passed = signal_mask::passes_fast(&crop, cfg);

    // Detector boxes in the crop's coordinates; a box outside the crop is
    // not detected at all.
    let to_crop = |b: [f64; 4]| -> Option<[f64; 4]> {
        let (fx, fy) = (f64::from(x), f64::from(y));
        let (cw, ch) = (f64::from(px.width), f64::from(px.height));
        let inside = b[0] >= fx && b[1] >= fy && b[2] <= fx + cw && b[3] <= fy + ch;
        inside.then(|| [b[0] - fx, b[1] - fy, b[2] - fx, b[3] - fy])
    };
    let rule: &LineAppearance = roi
        .line_appearance
        .as_ref()
        .expect("the preset has an appearance check");
    let kept = |b: Option<[f64; 4]>| -> bool {
        let Some(bbox) = b.and_then(to_crop) else {
            return false;
        };
        let crop_box = DetectedCrop {
            image: DynamicImage::new_rgba8(1, 1),
            bbox,
        };
        line_appearance::split_by_appearance(&crop, px.width, px.height, vec![crop_box], rule)
            .kept
            .len()
            == 1
    };
    Outcome {
        mask_passed,
        subtitle_kept: kept(frame.subtitle_box),
        decoy_kept: kept(frame.decoy_box),
    }
}

/// The decisions a correct preset makes on each content.
fn expected(content: Content) -> Outcome {
    match content {
        Content::Subtitle => Outcome {
            mask_passed: true,
            subtitle_kept: true,
            decoy_kept: false,
        },
        Content::DecoyOnly | Content::Empty => Outcome {
            mask_passed: false,
            subtitle_kept: false,
            decoy_kept: false,
        },
    }
}

const CONTENTS: [Content; 3] = [Content::Subtitle, Content::DecoyOnly, Content::Empty];

fn assert_correct_everywhere(geometry: &str, interface: Interface, resolutions: &[(u32, u32)]) {
    let roi = preset(geometry);
    for &(w, h) in resolutions {
        for content in CONTENTS {
            let outcome = run(&roi, &render(w, h, interface, content));
            assert_eq!(
                outcome,
                expected(content),
                "{interface:?} interface, {content:?} at {w}×{h}"
            );
        }
    }
}

#[test]
fn the_authoring_frame_itself_is_read_correctly() {
    // Sanity for every other test: at 1080p all three geometries are the
    // same crop, and the thresholds are what was typed.
    for geometry in [ANCHORED, ANCHORED_FIXED, STRETCH] {
        let roi = preset(geometry);
        let px = roi.spec().to_pixels(REF_W, REF_H);
        assert_eq!((px.width, px.height), (REF_ROI_W, REF_ROI_H), "{geometry}");
        let cfg = roi.signal_detection.as_ref().expect("mask");
        assert_eq!(cfg.floor_pixels(REF_ROI_AREA), FLOOR_PX);
    }
    assert_correct_everywhere(ANCHORED, Interface::GrowsWithScreen, &[(REF_W, REF_H)]);
}

#[test]
fn a_growing_interface_is_read_at_every_resolution() {
    assert_correct_everywhere(ANCHORED, Interface::GrowsWithScreen, &RESOLUTIONS);
}

#[test]
fn a_fixed_interface_is_read_at_every_resolution_with_fixed_ui_scale() {
    assert_correct_everywhere(ANCHORED_FIXED, Interface::FixedSize, &RESOLUTIONS);
}

#[test]
fn negative_control_a_fixed_interface_fails_when_scaled_with_resolution() {
    // The 28-px subtitle of a fixed interface measured against a ROI that
    // grew with the screen: at 4K the height range becomes 40–80 px and the
    // line is dropped. This is what `ui_scale: fixed` exists to prevent.
    let roi = preset(ANCHORED);
    let outcome = run(
        &roi,
        &render(3840, 2160, Interface::FixedSize, Content::Subtitle),
    );
    assert!(
        !outcome.subtitle_kept,
        "scaling a fixed interface should drop the subtitle at 4K: {outcome:?}"
    );
    let outcome = run(
        &roi,
        &render(1280, 720, Interface::FixedSize, Content::Subtitle),
    );
    assert!(
        !outcome.subtitle_kept,
        "scaling a fixed interface should drop the subtitle at 720p: {outcome:?}"
    );
}

#[test]
fn negative_control_a_stretched_area_fails_at_ultrawide() {
    // At 3440×1440 a stretched area is 34% wider than the anchored one while
    // the subtitle is not, so the mask floor (8599 px) rises above the
    // shortest line and its plate (7798 px); anchored, it is 6400.
    let roi = preset(STRETCH);
    let outcome = run(
        &roi,
        &render(3440, 1440, Interface::GrowsWithScreen, Content::Subtitle),
    );
    assert!(
        !outcome.mask_passed,
        "a stretched area should miss the shortest subtitle at 21:9: {outcome:?}"
    );
    // At 16:9 the stretched area is the anchored one, so it still works; the
    // failure is the aspect ratio, not the resolution.
    assert_correct_everywhere(
        STRETCH,
        Interface::GrowsWithScreen,
        &[(1280, 720), (2560, 1440), (3840, 2160)],
    );
}

#[test]
fn geometry_sanity_the_fixed_crop_has_reference_pixels_everywhere() {
    let roi = preset(ANCHORED_FIXED);
    for (w, h) in RESOLUTIONS {
        let px = roi.spec().to_pixels(w, h);
        assert_eq!((px.width, px.height), (REF_ROI_W, REF_ROI_H), "{w}×{h}");
    }
    let RoiGeometry::Anchored { ui_scale, .. } = roi.geometry else {
        panic!("anchored");
    };
    assert!(ui_scale.is_some());
}
