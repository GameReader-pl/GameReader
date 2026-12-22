//! Regression: the letter-height condition of `LineAppearance` gives the same
//! verdict for the same letters, whatever box the detector draws around them.
//!
//! It used to compare the detector box's height, and identical subtitles
//! landed on both sides of a learned range: DB's unclip pads a box by
//! `area × ratio / perimeter` (more for a long sentence than for a short
//! word), the box is the axis-aligned bound of a minimum-area rectangle (a
//! long line fitted 1.5° off horizontal gains ~25 px), and a box that reaches
//! the ROI edge is clamped. Each scenario carries a control proving the old
//! box ruler failed it.
//!
//! Frames are a 1152×162 subtitle band of a 1080p screen with glyph-like
//! lines: an 18-px x-height body, ascenders, descenders and accents.

use gr_core::{LineAppearance, LineHeightRange};
use gr_ocr::line_appearance::{self, LineMeasurement};
use gr_ocr::DetectedCrop;
use image::{DynamicImage, Rgba, RgbaImage};

const ROI_W: u32 = 1152;
const ROI_H: u32 = 162;
const SCENE: [u8; 3] = [70, 80, 90];
const WHITE: [u8; 3] = [245, 245, 245];

/// x-height of the subtitle font, in raw pixels.
const BODY: u32 = 18;
const ASCENDER: u32 = 7;
const DESCENDER: u32 = 6;
const GLYPH_W: u32 = 11;
/// PaddleOCR's default unclip ratio.
const UNCLIP: f64 = 1.6;
/// The editor learns `measured / 1.6 ..= measured × 1.6` from one line.
const LEARN_SPREAD: f32 = 1.6;

fn canvas(bg: [u8; 3]) -> RgbaImage {
    RgbaImage::from_pixel(ROI_W, ROI_H, Rgba([bg[0], bg[1], bg[2], 255]))
}

fn fill(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4], color: [u8; 3]) {
    for y in y0..y1.min(img.height()) {
        for x in x0..x1.min(img.width()) {
            img.put_pixel(x, y, Rgba([color[0], color[1], color[2], 255]));
        }
    }
}

/// How many glyphs of a line carry each extra mark: every `n`-th glyph.
#[derive(Clone, Copy)]
struct Marks {
    ascender: u32,
    descender: u32,
    accent: u32,
}

const PLAIN: Marks = Marks {
    ascender: 4,
    descender: 6,
    accent: 0,
};
/// Polish dialogue full of `ł`, `ż`, `ą`, `g`, `y`.
const BUSY: Marks = Marks {
    ascender: 2,
    descender: 3,
    accent: 3,
};

/// Draws `glyphs` letters of `body` px x-height, the body starting at `top`,
/// and returns the ink's extent `[left, top, right, bottom]` (all marks
/// included, the way a detector's text region covers them).
fn line(
    img: &mut RgbaImage,
    left: u32,
    top: u32,
    glyphs: u32,
    body: u32,
    marks: Marks,
) -> [u32; 4] {
    let scale = |v: u32| v * body / BODY;
    let (asc, desc, gw) = (scale(ASCENDER), scale(DESCENDER), scale(GLYPH_W));
    let stroke = (body / 9).max(2);
    let bottom = top + body;
    let mut extent = [left, top, left + glyphs * gw, bottom];
    let every = |n: u32, i: u32| n > 0 && i % n == n - 1;
    for i in 0..glyphs {
        let x = left + i * gw;
        let inner = gw - stroke - 1;
        // An `n`/`o`-like body: a top bar, two stems, a bottom bar.
        fill(img, [x, top, x + inner, top + stroke], WHITE);
        fill(img, [x, top, x + stroke, bottom], WHITE);
        fill(img, [x + inner - stroke, top, x + inner, bottom], WHITE);
        fill(img, [x, bottom - stroke, x + inner, bottom], WHITE);
        if every(marks.ascender, i) {
            fill(img, [x, top - asc, x + stroke, top], WHITE);
            extent[1] = extent[1].min(top - asc);
        }
        if every(marks.descender, i) {
            fill(
                img,
                [x + inner - stroke, bottom, x + inner, bottom + desc],
                WHITE,
            );
            extent[3] = extent[3].max(bottom + desc);
        }
        if every(marks.accent, i) {
            let y = top - asc - stroke - 1;
            fill(img, [x + stroke, y, x + 2 * stroke + 1, y + stroke], WHITE);
            extent[1] = extent[1].min(y);
        }
    }
    extent
}

/// The box a DB detector returns for a text region `ink`: unclipped by
/// `area × ratio / perimeter`, fitted `tilt_deg` off horizontal, and clamped
/// to the ROI.
fn detector_box(ink: [u32; 4], tilt_deg: f64) -> [f64; 4] {
    let (w, h) = (f64::from(ink[2] - ink[0]), f64::from(ink[3] - ink[1]));
    let offset = w * h * UNCLIP / (2.0 * (w + h));
    let lean = (w + 2.0 * offset) * tilt_deg.to_radians().tan() / 2.0;
    [
        (f64::from(ink[0]) - offset).max(0.0),
        (f64::from(ink[1]) - offset - lean).max(0.0),
        (f64::from(ink[2]) + offset).min(f64::from(ROI_W)),
        (f64::from(ink[3]) + offset + lean).min(f64::from(ROI_H)),
    ]
}

fn measure(img: &RgbaImage, bbox: [f64; 4]) -> LineMeasurement {
    let raw = DynamicImage::ImageRgba8(img.clone());
    line_appearance::inspect_boxes(&raw, ROI_W, ROI_H, &[bbox], None)[0]
        .measurement
        .expect("the box maps onto the ROI")
}

fn kept(img: &RgbaImage, bbox: [f64; 4], rule: &LineAppearance) -> bool {
    let raw = DynamicImage::ImageRgba8(img.clone());
    let crop = DetectedCrop {
        image: DynamicImage::new_rgba8(1, 1),
        bbox,
    };
    let split = line_appearance::split_by_appearance(&raw, ROI_W, ROI_H, vec![crop], rule);
    split.kept.len() == 1
}

/// The range the editor's "To jest napis" learns from one measured line.
fn learned_from(height_ratio: f32) -> LineAppearance {
    LineAppearance {
        height: Some(LineHeightRange {
            min_ratio: height_ratio / LEARN_SPREAD,
            max_ratio: (height_ratio * LEARN_SPREAD).min(1.0),
        }),
        ..LineAppearance::default()
    }
}

fn box_share(bbox: [f64; 4]) -> f32 {
    ((bbox[3].ceil() - bbox[1].floor()) / f64::from(ROI_H)) as f32
}

/// The letter body as a share of the ROI.
fn body_share(body: u32) -> f32 {
    (f64::from(body) / f64::from(ROI_H)) as f32
}

/// One frame with one line on it, and the box detection reports.
struct Shot {
    img: RgbaImage,
    bbox: [f64; 4],
}

fn shot(glyphs: u32, top: u32, marks: Marks, tilt_deg: f64) -> Shot {
    let mut img = canvas(SCENE);
    let ink = line(&mut img, 40, top, glyphs, BODY, marks);
    Shot {
        bbox: detector_box(ink, tilt_deg),
        img,
    }
}

#[test]
fn a_short_word_and_a_long_tilted_sentence_measure_the_same_letters() {
    let word = shot(3, 80, PLAIN, 0.0);
    let sentence = shot(95, 80, PLAIN, 1.5);
    let rule = learned_from(measure(&word.img, word.bbox).height_ratio);

    // Control: the boxes alone disagree by more than the learned spread.
    let old = learned_from(box_share(word.bbox));
    let old_range = old.height.expect("range");
    assert!(
        box_share(sentence.bbox) > old_range.max_ratio,
        "the box ruler must fail this scene: sentence box {} vs word-learned max {}",
        box_share(sentence.bbox),
        old_range.max_ratio
    );

    for (name, s) in [("word", &word), ("sentence", &sentence)] {
        let m = measure(&s.img, s.bbox);
        assert_eq!(
            m.height_ratio,
            body_share(BODY),
            "{name} measures its x-height"
        );
        assert!(
            kept(&s.img, s.bbox, &rule),
            "{name} passes the learned range"
        );
    }
}

#[test]
fn a_line_clamped_by_the_roi_edge_keeps_its_letter_height() {
    // The subtitle sits 10 px below the ROI's top: unclip pushes its box
    // past the edge, where it is clamped short.
    let edge = shot(40, 10, PLAIN, 0.0);
    let centred = shot(40, 80, PLAIN, 0.0);
    assert!(
        box_share(edge.bbox) < box_share(centred.bbox),
        "control: the clamped box is shorter"
    );
    let m_edge = measure(&edge.img, edge.bbox);
    let m_centred = measure(&centred.img, centred.bbox);
    assert_eq!(m_edge.height_ratio, m_centred.height_ratio);
}

#[test]
fn accents_and_descenders_do_not_change_the_letter_height() {
    let plain = shot(40, 80, PLAIN, 0.0);
    let busy = shot(40, 80, BUSY, 0.0);
    assert!(
        box_share(busy.bbox) > box_share(plain.bbox),
        "control: the busy line's box is taller"
    );
    assert_eq!(
        measure(&plain.img, plain.bbox).height_ratio,
        measure(&busy.img, busy.bbox).height_ratio
    );
}

#[test]
fn two_lines_merged_into_one_box_measure_as_one_line() {
    let mut img = canvas(SCENE);
    let first = line(&mut img, 40, 40, 60, BODY, PLAIN);
    let second = line(&mut img, 40, 40 + BODY + 26, 60, BODY, PLAIN);
    let merged = detector_box([first[0], first[1], first[2], second[3]], 0.0);
    assert_eq!(measure(&img, merged).height_ratio, body_share(BODY));
}

#[test]
fn a_striped_scene_behind_unboxed_text_does_not_inflate_the_height() {
    // A fence: bright posts through every row, behind the subtitle.
    let mut img = canvas(SCENE);
    for x in (0..ROI_W).step_by(23) {
        fill(&mut img, [x, 0, x + 3, ROI_H], [200, 190, 170]);
    }
    let ink = line(&mut img, 40, 80, 50, BODY, PLAIN);
    let bbox = detector_box(ink, 0.0);
    assert_eq!(measure(&img, bbox).height_ratio, body_share(BODY));
}

#[test]
fn larger_and_smaller_text_still_fail_the_learned_range() {
    let subtitle = shot(30, 80, PLAIN, 0.0);
    let rule = learned_from(measure(&subtitle.img, subtitle.bbox).height_ratio);

    let mut sign = canvas(SCENE);
    let big = line(&mut sign, 40, 40, 8, BODY * 2, PLAIN);
    let big = detector_box(big, 0.0);
    assert!(
        !kept(&sign, big, &rule),
        "a sign at twice the size is dropped"
    );

    let mut fine_print = canvas(SCENE);
    let small = line(&mut fine_print, 40, 80, 40, 9, PLAIN);
    let small = detector_box(small, 0.0);
    assert!(
        !kept(&fine_print, small, &rule),
        "fine print at half the size is dropped"
    );
}

#[test]
fn a_box_without_ink_falls_back_to_its_own_height() {
    let img = canvas(SCENE);
    let bbox = [100.0, 50.0, 500.0, 90.0];
    assert_eq!(measure(&img, bbox).height_ratio, body_share(40));
}
