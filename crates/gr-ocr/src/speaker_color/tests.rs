use gr_core::{SpeakerLineColor, SubtitleSignal};
use image::{DynamicImage, Rgba, RgbaImage};

use super::split_by_color;
use crate::engine::DetectedCrop;

const LIGHT_PANEL: [u8; 3] = [175, 215, 220];
const DARK_PANEL: [u8; 3] = [20, 24, 30];
const BLACK_TEXT: [u8; 3] = [15, 15, 15];
const WHITE_TEXT: [u8; 3] = [245, 245, 245];
const PINK_NAME: [u8; 3] = [240, 110, 170];
const CYAN_NAME: [u8; 3] = [90, 190, 230];
const YELLOW_NAME: [u8; 3] = [250, 215, 40];

fn canvas(w: u32, h: u32, bg: [u8; 3]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba([bg[0], bg[1], bg[2], 255]))
}

/// Glyph-like ink: 2-px strokes every 4 px across `x0..x1`, rows `y0..y1`.
fn ink(img: &mut RgbaImage, (x0, x1): (u32, u32), (y0, y1): (u32, u32), color: [u8; 3]) {
    for x in (x0..x1).filter(|x| (x - x0) % 4 < 2) {
        for y in y0..y1 {
            img.put_pixel(x, y, Rgba([color[0], color[1], color[2], 255]));
        }
    }
}

/// A crop for a raw-space box, as detection would report it on a 2× upscaled
/// preprocessed image.
fn crop_2x(raw: [u32; 4]) -> DetectedCrop {
    let bbox = raw.map(|v| f64::from(v) * 2.0);
    let w = (raw[2] - raw[0]) * 2;
    let h = (raw[3] - raw[1]) * 2;
    DetectedCrop {
        image: DynamicImage::ImageLuma8(image::GrayImage::new(w, h)),
        bbox,
    }
}

fn signal(color: [u8; 3]) -> SubtitleSignal {
    SubtitleSignal::new(color, 50)
}

#[test]
fn keep_colour_drops_a_differently_coloured_name_line() {
    // Carpe Diem: pink "Ai" above black dialogue on a light panel.
    let mut img = canvas(400, 80, LIGHT_PANEL);
    ink(&mut img, (10, 40), (8, 26), PINK_NAME);
    ink(&mut img, (10, 380), (42, 62), BLACK_TEXT);
    let raw = DynamicImage::ImageRgba8(img);
    let rule = SpeakerLineColor {
        keep: vec![signal(BLACK_TEXT)],
        ..SpeakerLineColor::default()
    };
    let crops = vec![crop_2x([6, 4, 44, 30]), crop_2x([6, 38, 384, 66])];
    let split = split_by_color(&raw, 800, 160, crops, &rule);
    assert_eq!(split.dropped.len(), 1, "the name line is dropped");
    assert_eq!(split.kept.len(), 1, "the dialogue line stays");
    assert!(
        split.kept[0].bbox[1] > 70.0,
        "the kept line is the lower one"
    );
}

#[test]
fn keep_colour_drops_a_yellow_name_over_white_dialogue() {
    // Diana / Nicholas / Ken: yellow name box above white dialogue.
    let mut img = canvas(300, 80, DARK_PANEL);
    ink(&mut img, (120, 170), (6, 24), YELLOW_NAME);
    ink(&mut img, (10, 290), (42, 62), WHITE_TEXT);
    let raw = DynamicImage::ImageRgba8(img);
    let rule = SpeakerLineColor {
        keep: vec![signal(WHITE_TEXT)],
        ..SpeakerLineColor::default()
    };
    let crops = vec![crop_2x([116, 2, 174, 28]), crop_2x([6, 38, 294, 66])];
    let split = split_by_color(&raw, 600, 160, crops, &rule);
    assert_eq!(split.dropped.len(), 1);
    assert_eq!(split.kept.len(), 1);
}

#[test]
fn drop_colour_removes_label_lines_only() {
    let mut img = canvas(300, 80, DARK_PANEL);
    ink(&mut img, (120, 170), (6, 24), YELLOW_NAME);
    ink(&mut img, (10, 290), (42, 62), WHITE_TEXT);
    let raw = DynamicImage::ImageRgba8(img);
    let rule = SpeakerLineColor {
        drop: vec![signal(YELLOW_NAME)],
        ..SpeakerLineColor::default()
    };
    let crops = vec![crop_2x([116, 2, 174, 28]), crop_2x([6, 38, 294, 66])];
    let split = split_by_color(&raw, 600, 160, crops, &rule);
    assert_eq!(split.dropped.len(), 1);
    assert_eq!(split.kept.len(), 1);
}

#[test]
fn inline_label_is_trimmed_when_enabled() {
    // [Gorman] in cyan, then white dialogue on the same line.
    let mut img = canvas(400, 40, DARK_PANEL);
    ink(&mut img, (10, 70), (10, 30), CYAN_NAME);
    ink(&mut img, (90, 390), (10, 30), WHITE_TEXT);
    let raw = DynamicImage::ImageRgba8(img);
    let mut rule = SpeakerLineColor {
        keep: vec![signal(WHITE_TEXT)],
        ..SpeakerLineColor::default()
    };
    let line = || vec![crop_2x([4, 6, 396, 34])];

    let untouched = split_by_color(&raw, 800, 80, line(), &rule);
    assert_eq!(untouched.trimmed, 0, "trimming is opt-in");
    assert_eq!(untouched.kept[0].bbox[0], 8.0);

    rule.trim_inline_labels = true;
    let split = split_by_color(&raw, 800, 80, line(), &rule);
    assert_eq!(split.trimmed, 1);
    let kept = &split.kept[0];
    // The cut lands in the gap between x=70 and x=90 (raw), i.e. 140..180 here.
    assert!((140.0..=180.0).contains(&kept.bbox[0]), "{:?}", kept.bbox);
    assert!(
        kept.image.width() < 784,
        "the crop image lost its label part"
    );
}

#[test]
fn dialogue_without_a_label_is_never_trimmed() {
    let mut img = canvas(400, 40, DARK_PANEL);
    ink(&mut img, (10, 390), (10, 30), WHITE_TEXT);
    let raw = DynamicImage::ImageRgba8(img);
    let rule = SpeakerLineColor {
        keep: vec![signal(WHITE_TEXT)],
        trim_inline_labels: true,
        ..SpeakerLineColor::default()
    };
    let split = split_by_color(&raw, 800, 80, vec![crop_2x([4, 6, 396, 34])], &rule);
    assert_eq!(split.trimmed, 0);
    assert_eq!(split.kept.len(), 1);
    assert!(split.dropped.is_empty());
}

#[test]
fn unplaceable_boxes_are_kept() {
    let raw = DynamicImage::ImageRgba8(canvas(10, 10, DARK_PANEL));
    let rule = SpeakerLineColor {
        keep: vec![signal(WHITE_TEXT)],
        ..SpeakerLineColor::default()
    };
    let crop = DetectedCrop {
        image: DynamicImage::ImageLuma8(image::GrayImage::new(4, 4)),
        bbox: [500.0, 500.0, 600.0, 600.0],
    };
    let split = split_by_color(&raw, 20, 20, vec![crop], &rule);
    assert_eq!(split.kept.len(), 1);
}
