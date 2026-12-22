//! Line-appearance check for the ROI preview: removes the lines the live path
//! would drop before recognition, and attaches measurements so the preset
//! editor can learn a profile from a correct line.
//!
//! The preview recognises every detected crop, so the check runs here on the
//! recognised lines' boxes; the verdict is the same function the live path
//! applies to the crops (`gr_ocr::line_appearance`).

use gr_core::RoiPreset;
use gr_ocr::line_appearance::inspect_boxes;
use gr_ocr::OcrTextLine;
use image::DynamicImage;

use crate::commands::dev_preview::types::{AppearanceRejectedLine, PreviewLine};

/// Splits `lines` (boxes in `prepared`'s coordinates) into the lines the
/// ROI's check keeps and the ones it removes. With no active check every line
/// is kept.
pub fn split_lines(
    lines: Vec<OcrTextLine>,
    raw: &DynamicImage,
    prepared: &DynamicImage,
    roi: &RoiPreset,
) -> (Vec<OcrTextLine>, Vec<AppearanceRejectedLine>) {
    let Some(rule) = roi.active_line_appearance() else {
        return (lines, Vec::new());
    };
    let boxes: Vec<[f64; 4]> = lines.iter().filter_map(|line| line.bbox).collect();
    if boxes.len() != lines.len() {
        // A line without a box cannot be placed on the capture; the live path
        // never produces one, so keep the preview unfiltered rather than guess.
        return (lines, Vec::new());
    }
    let inspections = inspect_boxes(raw, prepared.width(), prepared.height(), &boxes, Some(rule));
    let mut kept = Vec::with_capacity(lines.len());
    let mut rejected = Vec::new();
    for (line, inspection) in lines.into_iter().zip(inspections) {
        match inspection.miss {
            Some(miss) => rejected.push(AppearanceRejectedLine {
                line: PreviewLine {
                    text: line.text,
                    confidence: line.confidence,
                    bbox: line.bbox,
                    appearance: inspection.measurement,
                },
                miss,
            }),
            None => kept.push(line),
        }
    }
    (kept, rejected)
}

/// Fills each kept line's measurement from its (possibly merged) box.
pub fn attach_measurements(lines: &mut [PreviewLine], raw: &DynamicImage, prepared: &DynamicImage) {
    let placed: Vec<(usize, [f64; 4])> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| line.bbox.map(|bbox| (i, bbox)))
        .collect();
    let boxes: Vec<[f64; 4]> = placed.iter().map(|&(_, bbox)| bbox).collect();
    let inspections = inspect_boxes(raw, prepared.width(), prepared.height(), &boxes, None);
    for ((index, _), inspection) in placed.into_iter().zip(inspections) {
        lines[index].appearance = inspection.measurement;
    }
}

#[cfg(test)]
mod tests {
    use gr_core::{LineAppearance, LineInkRule, RoiGeometry, RoiRect, SubtitleSignal};
    use image::{Rgba, RgbaImage};

    use super::*;

    fn roi(line_appearance: Option<LineAppearance>) -> RoiPreset {
        RoiPreset {
            name: "subtitle".to_owned(),
            rect: RoiRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            geometry: RoiGeometry::Stretch,
            preprocessing: vec![],
            signal_detection: None,
            center_line_filter: None,
            line_appearance,
            strip_speaker_prefix: false,
            multi_line: None,
            speaker_label: None,
        }
    }

    fn fill(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4], [r, g, b]: [u8; 3], striped: bool) {
        for y in y0..y1 {
            for x in (x0..x1).filter(|x| !striped || x % 4 < 2) {
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
    }

    /// White plate with red letters on rows 2..28; navy box with white text
    /// on rows 34..66.
    fn frame() -> DynamicImage {
        let mut img = RgbaImage::from_pixel(200, 70, Rgba([120, 110, 100, 255]));
        fill(&mut img, [60, 2, 140, 28], [240, 240, 240], false);
        fill(&mut img, [66, 8, 134, 22], [200, 30, 40], true);
        fill(&mut img, [10, 34, 190, 66], [55, 56, 76], false);
        fill(&mut img, [20, 42, 180, 58], [245, 245, 245], true);
        DynamicImage::ImageRgba8(img)
    }

    fn line(text: &str, bbox: [f64; 4]) -> OcrTextLine {
        OcrTextLine {
            text: text.to_owned(),
            text_unstripped: None,
            confidence: 0.9,
            bbox: Some(bbox),
        }
    }

    #[test]
    fn a_plate_is_reported_and_subtitles_are_kept() {
        let raw = frame();
        let rule = LineAppearance {
            ink: Some(LineInkRule {
                colors: vec![SubtitleSignal::new([245, 245, 245], 48)],
                ..LineInkRule::default()
            }),
            ..LineAppearance::default()
        };
        let lines = vec![
            line("BRR RRT", [62.0, 4.0, 138.0, 26.0]),
            line("Mówię ci,", [14.0, 38.0, 186.0, 62.0]),
        ];
        let (kept, rejected) = split_lines(lines, &raw, &raw, &roi(Some(rule)));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "Mówię ci,");
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].line.text, "BRR RRT");
        assert!(
            rejected[0].line.appearance.is_some(),
            "the editor can show why"
        );
    }

    #[test]
    fn without_a_check_every_line_is_kept_and_measured() {
        let raw = frame();
        let lines = vec![line("Mówię ci,", [14.0, 38.0, 186.0, 62.0])];
        let (kept, rejected) = split_lines(lines, &raw, &raw, &roi(None));
        assert!(rejected.is_empty());
        let mut preview: Vec<PreviewLine> = kept
            .into_iter()
            .map(|l| PreviewLine {
                text: l.text,
                confidence: l.confidence,
                bbox: l.bbox,
                appearance: None,
            })
            .collect();
        attach_measurements(&mut preview, &raw, &raw);
        let measured = preview[0].appearance.expect("measured");
        assert_eq!(measured.background, [55, 56, 76]);
        assert!(measured.ink_color.iter().all(|&c| c > 230));
    }
}
