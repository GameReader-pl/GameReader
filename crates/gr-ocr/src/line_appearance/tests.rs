use gr_core::{LineAppearance, LineBackgroundRule, LineHeightRange, LineInkRule, SubtitleSignal};
use image::{DynamicImage, Rgba, RgbaImage};

use super::{
    inspect_boxes, split_by_appearance, AppearanceMiss, LineMeasurement, LEARN_INK_TOLERANCE,
};
use crate::engine::DetectedCrop;

const SCENE: [u8; 3] = [120, 110, 100];
const SKY: [u8; 3] = [200, 215, 230];
const NAVY_BOX: [u8; 3] = [55, 56, 76];
const WHITE_TEXT: [u8; 3] = [245, 245, 245];
const BLACK_OUTLINE: [u8; 3] = [15, 15, 15];
const PLATE: [u8; 3] = [240, 240, 240];
const PLATE_TEXT: [u8; 3] = [200, 30, 40];

/// Plate and subtitle rows on the 600×200 ROI, in raw pixels.
const PLATE_BOX: [u32; 4] = [254, 40, 346, 70];
const ROW_1: [u32; 4] = [110, 126, 490, 154];
const ROW_2: [u32; 4] = [110, 156, 490, 184];

fn canvas(w: u32, h: u32, bg: [u8; 3]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba([bg[0], bg[1], bg[2], 255]))
}

fn fill(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4], color: [u8; 3]) {
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, Rgba([color[0], color[1], color[2], 255]));
        }
    }
}

/// Glyph-like ink: 2-px strokes every 4 px.
fn ink(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4], color: [u8; 3]) {
    for x in (x0..x1).filter(|x| (x - x0) % 4 < 2) {
        fill(img, [x, y0, x + 1, y1], color);
    }
}

/// Outlined glyphs: black edge, white fill, black edge, gap.
fn outlined(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4]) {
    for x in x0..x1 {
        let color = match (x - x0) % 6 {
            0 | 4 => BLACK_OUTLINE,
            1..=3 => WHITE_TEXT,
            _ => continue,
        };
        fill(img, [x, y0, x + 1, y1], color);
    }
}

/// The GTA-style frame: subtitle rows on a navy box, a licence plate with red
/// letters above them on the centre axis.
fn boxed_scene() -> RgbaImage {
    let mut img = canvas(600, 200, SCENE);
    fill(&mut img, [250, 35, 350, 75], PLATE);
    ink(&mut img, [262, 46, 338, 64], PLATE_TEXT);
    fill(&mut img, [100, 120, 500, 190], NAVY_BOX);
    ink(&mut img, [120, 132, 480, 148], WHITE_TEXT);
    ink(&mut img, [120, 162, 480, 178], WHITE_TEXT);
    img
}

/// Crops as detection reports them on a `scale`× upscaled preprocessed image.
fn crops(boxes: &[[u32; 4]], scale: f64) -> Vec<DetectedCrop> {
    boxes
        .iter()
        .map(|b| DetectedCrop {
            image: DynamicImage::ImageLuma8(image::GrayImage::new(1, 1)),
            bbox: b.map(|v| f64::from(v) * scale),
        })
        .collect()
}

fn measured(
    raw: &DynamicImage,
    w: u32,
    h: u32,
    boxes: &[[u32; 4]],
    scale: f64,
) -> Vec<Option<LineMeasurement>> {
    let boxes: Vec<[f64; 4]> = boxes
        .iter()
        .map(|b| b.map(|v| f64::from(v) * scale))
        .collect();
    inspect_boxes(raw, w, h, &boxes, None)
        .into_iter()
        .map(|inspection| inspection.measurement)
        .collect()
}

fn signal(color: [u8; 3]) -> SubtitleSignal {
    SubtitleSignal::new(color, LEARN_INK_TOLERANCE)
}

fn ink_rule(colors: &[[u8; 3]]) -> LineAppearance {
    LineAppearance {
        ink: Some(LineInkRule {
            colors: colors.iter().copied().map(signal).collect(),
            ..LineInkRule::default()
        }),
        ..LineAppearance::default()
    }
}

fn split(
    img: RgbaImage,
    boxes: &[[u32; 4]],
    rule: &LineAppearance,
) -> (Vec<[f64; 4]>, Vec<AppearanceMiss>) {
    let (w, h) = (img.width() * 2, img.height() * 2);
    let raw = DynamicImage::ImageRgba8(img);
    let out = split_by_appearance(&raw, w, h, crops(boxes, 2.0), rule);
    let kept = out.kept.iter().map(|c| c.bbox.map(|v| v / 2.0)).collect();
    let misses = out.dropped.iter().map(|(_, miss)| *miss).collect();
    (kept, misses)
}

#[test]
fn text_colour_drops_a_plate_and_keeps_boxed_subtitles() {
    let (kept, misses) = split(
        boxed_scene(),
        &[PLATE_BOX, ROW_1, ROW_2],
        &ink_rule(&[WHITE_TEXT]),
    );
    assert_eq!(
        misses,
        vec![AppearanceMiss::Ink],
        "red plate letters are not subtitle ink"
    );
    assert_eq!(kept.len(), 2, "both subtitle rows stay: {kept:?}");
}

#[test]
fn background_colour_drops_a_line_off_the_subtitle_box() {
    let rule = LineAppearance {
        background: Some(LineBackgroundRule {
            colors: vec![SubtitleSignal::new(NAVY_BOX, 20)],
        }),
        ..LineAppearance::default()
    };
    let (kept, misses) = split(boxed_scene(), &[PLATE_BOX, ROW_1, ROW_2], &rule);
    assert_eq!(misses, vec![AppearanceMiss::Background]);
    assert_eq!(kept.len(), 2);
}

#[test]
fn outlined_subtitles_without_a_box_pass_on_a_bright_scene() {
    // White fill barely differs from the sky, so the outline is the ink the
    // check sees; an author samples both colours.
    let mut img = canvas(600, 200, SKY);
    fill(&mut img, [250, 35, 350, 75], PLATE);
    ink(&mut img, [262, 46, 338, 64], PLATE_TEXT);
    outlined(&mut img, [120, 132, 480, 148]);
    let rule = ink_rule(&[WHITE_TEXT, BLACK_OUTLINE]);
    let (kept, misses) = split(img, &[PLATE_BOX, ROW_1], &rule);
    assert_eq!(misses, vec![AppearanceMiss::Ink], "the plate still goes");
    assert_eq!(kept.len(), 1, "the outlined row stays");
}

#[test]
fn height_range_drops_lines_outside_it() {
    let rule = LineAppearance {
        height: Some(LineHeightRange {
            min_ratio: 0.05,
            max_ratio: 0.1,
        }),
        ..LineAppearance::default()
    };
    // ROW_1's letters are 16/200 = 0.08 of the ROI (its 28-px box pads
    // them); a sign with 40-px letters is 0.2.
    let mut img = boxed_scene();
    ink(&mut img, [120, 40, 240, 80], WHITE_TEXT);
    let sign = [110, 30, 250, 90];
    let (kept, misses) = split(img, &[ROW_1, sign], &rule);
    assert_eq!(misses, vec![AppearanceMiss::Height]);
    assert_eq!(kept.len(), 1);
}

#[test]
fn verdict_and_measurement_hold_across_resolutions() {
    let rule = ink_rule(&[WHITE_TEXT]);
    let small = boxed_scene();
    let large = image::imageops::resize(&small, 1200, 400, image::imageops::FilterType::Nearest);
    let double = |b: [u32; 4]| b.map(|v| v * 2);
    let at_1x = split(small.clone(), &[PLATE_BOX, ROW_1], &rule);
    let at_2x = split(large.clone(), &[double(PLATE_BOX), double(ROW_1)], &rule);
    assert_eq!(at_1x.1, at_2x.1, "same misses at both resolutions");
    assert_eq!(at_1x.0.len(), at_2x.0.len());

    let measure = |img: RgbaImage, b: [u32; 4]| {
        let (w, h) = (img.width(), img.height());
        measured(&DynamicImage::ImageRgba8(img), w, h, &[b], 1.0)[0]
            .expect("box maps onto the image")
    };
    let m1 = measure(small, ROW_1);
    let m2 = measure(large, double(ROW_1));
    assert!(
        (m1.height_ratio - m2.height_ratio).abs() < 1e-6,
        "height is a share of the ROI, not pixels: {} vs {}",
        m1.height_ratio,
        m2.height_ratio
    );
}

#[test]
fn a_dimmer_capture_still_passes_a_learned_colour() {
    // Tone-mapped HDR and compositor-converted captures can land a little
    // darker than the frame the author learned from.
    let mut img = boxed_scene();
    for px in img.pixels_mut() {
        for c in &mut px.0[..3] {
            *c = (f32::from(*c) * 0.85) as u8;
        }
    }
    let (kept, misses) = split(img, &[PLATE_BOX, ROW_1, ROW_2], &ink_rule(&[WHITE_TEXT]));
    assert_eq!(misses, vec![AppearanceMiss::Ink]);
    assert_eq!(kept.len(), 2);
}

#[test]
fn an_inactive_profile_keeps_everything() {
    let (kept, misses) = split(
        boxed_scene(),
        &[PLATE_BOX, ROW_1, ROW_2],
        &LineAppearance::default(),
    );
    assert!(misses.is_empty());
    assert_eq!(kept.len(), 3);
}

#[test]
fn measurement_reports_text_colour_background_and_height() {
    let img = boxed_scene();
    let raw = DynamicImage::ImageRgba8(img);
    let measured = measured(&raw, 1200, 400, &[ROW_1, PLATE_BOX], 2.0);
    let row = measured[0].expect("row maps");
    assert!(
        row.ink_color.iter().all(|&c| c > 230),
        "dominant ink is the white text: {:?}",
        row.ink_color
    );
    assert_eq!(row.background, NAVY_BOX);
    assert!(row.ink_share > 0.8, "ink share {}", row.ink_share);
    // The 16-px letters, not the 28-px box around them.
    assert!((row.height_ratio - 0.08).abs() < 1e-3);
    let plate = measured[1].expect("plate maps");
    assert_eq!(plate.background, PLATE);
    assert!(plate.ink_color[0] > 150 && plate.ink_color[1] < 80);
}

#[test]
fn inspection_reports_the_same_verdict_as_the_split() {
    let raw = DynamicImage::ImageRgba8(boxed_scene());
    let rule = ink_rule(&[WHITE_TEXT]);
    let boxes = [PLATE_BOX, ROW_1].map(|b| b.map(f64::from));
    let inspected = inspect_boxes(&raw, 600, 200, &boxes, Some(&rule));
    let misses: Vec<_> = inspected.iter().map(|i| i.miss).collect();
    assert_eq!(misses, vec![Some(AppearanceMiss::Ink), None]);
    let unruled = inspect_boxes(&raw, 600, 200, &boxes, None);
    assert!(unruled
        .iter()
        .all(|i| i.miss.is_none() && i.measurement.is_some()));
}

/// A tight subtitle box with its text near the bottom edge, the way the
/// detector pads it: 12 px past the text on every side, so the box's whole
/// edge lies on `scene` while the text sits on the navy box.
fn tight_box_on(scene: [u8; 3]) -> (RgbaImage, [u32; 4]) {
    let mut img = canvas(600, 200, scene);
    fill(&mut img, [100, 118, 500, 165], NAVY_BOX);
    ink(&mut img, [110, 128, 490, 162], WHITE_TEXT);
    (img, [98, 116, 502, 174])
}

fn navy_background_rule() -> LineAppearance {
    LineAppearance {
        background: Some(LineBackgroundRule {
            colors: vec![SubtitleSignal::new(NAVY_BOX, 15)],
        }),
        ..LineAppearance::default()
    }
}

/// What the old check compared: one colour from the box's edge.
fn edge_colour_matches(img: &RgbaImage, [x0, y0, x1, y1]: [u32; 4], rule: &LineAppearance) -> bool {
    let edge =
        crate::line_pixels::border_median(img, crate::line_pixels::Region { x0, y0, x1, y1 });
    let colors = &rule.background.as_ref().expect("background rule").colors;
    crate::line_pixels::matches_any(colors, edge[0], edge[1], edge[2])
}

#[test]
fn a_padded_box_past_a_tight_subtitle_box_still_sits_on_it() {
    // A dark street close to the box colour: an edge median mixes the two.
    let (img, line) = tight_box_on([50, 45, 45]);
    let rule = navy_background_rule();
    assert!(
        !edge_colour_matches(&img, line, &rule),
        "control: the box edge lies on the street, so an edge colour cannot prove the box"
    );

    let (kept, misses) = split(img.clone(), &[line], &rule);
    assert_eq!(misses, vec![], "the text sits on the navy box");
    assert_eq!(kept.len(), 1);

    let (w, h) = (img.width() * 2, img.height() * 2);
    let raw = DynamicImage::ImageRgba8(img);
    let measurement = measured(&raw, w, h, &[line], 2.0)[0].expect("box maps onto the capture");
    assert_eq!(
        measurement.background, NAVY_BOX,
        "the learned background is the box between the glyphs, not the street"
    );
}

#[test]
fn a_solid_red_room_is_not_mistaken_for_the_subtitle_box() {
    // The room fills the ROI. A boxed subtitle whose padding reaches the red
    // wall stays; text painted straight on the wall goes, however much of the
    // ROI the wall covers.
    const RED_ROOM: [u8; 3] = [170, 30, 30];
    let (mut img, subtitle) = tight_box_on(RED_ROOM);
    ink(&mut img, [200, 40, 400, 60], WHITE_TEXT);
    let wall_text = [196, 36, 404, 64];
    let rule = navy_background_rule();
    assert!(
        !edge_colour_matches(&img, subtitle, &rule),
        "control: the subtitle box's edge reads the red wall"
    );

    let (kept, misses) = split(img, &[wall_text, subtitle], &rule);
    assert_eq!(
        misses,
        vec![AppearanceMiss::Background],
        "the wall text goes"
    );
    assert_eq!(
        kept,
        vec![subtitle.map(f64::from)],
        "the boxed subtitle stays"
    );
}
