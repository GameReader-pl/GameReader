//! Model-free guards for filtering, tracking and pack segmentation.

use gr_core::{segment_lines_starts_with, RoiPreset, SubtitleEntry, SubtitleId, SubtitlesFile};
use gr_ocr::{
    filter_lines_by_gates, sort_reading_order, OcrTextLine, PipelineSettings, RoiLineTracker,
    TrackedEmission,
};
use serde_json::json;

const FIRST: &str = "Otwórz szeroko bramę i zaczekaj na posłańca.";
const SECOND: &str = "Zostań na posterunku, musimy przygotować miejsce dla gości.";

fn roi() -> RoiPreset {
    serde_json::from_value(json!({
        "name": "captions",
        "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
        "multi_line": { "coalesce_frames": 0, "forget_frames": 5 }
    }))
    .unwrap()
}

fn line(text: &str, y: f64, confidence: f32) -> OcrTextLine {
    OcrTextLine {
        bbox: Some([10.0, y, 490.0, y + 10.0]),
        ..OcrTextLine::new(text, confidence)
    }
}

fn emit(tracker: &mut RoiLineTracker, lines: Vec<OcrTextLine>) -> Vec<TrackedEmission> {
    let mut kept = filter_lines_by_gates(lines, &PipelineSettings::default(), &roi(), 500).kept;
    sort_reading_order(&mut kept);
    tracker.observe(&kept)
}

fn resolved(runs: &[TrackedEmission]) -> Vec<String> {
    let subtitles = SubtitlesFile::from_entries(
        [
            ("prefix", "Otwórz szeroko bramę"),
            ("first", FIRST),
            ("second", SECOND),
            ("short", "Tak."),
        ]
        .into_iter()
        .map(|(id, text)| SubtitleEntry {
            id: SubtitleId::new(id),
            text: text.into(),
            texts: Default::default(),
        })
        .collect(),
    );
    runs.iter()
        .flat_map(|run| {
            let texts: Vec<&str> = run.lines.iter().map(|line| line.text.as_str()).collect();
            segment_lines_starts_with(&subtitles, &texts, 0.85)
        })
        .map(|hit| hit.id.as_str().to_owned())
        .collect()
}

#[test]
fn unordered_speakers_with_a_foreign_line_resolve_in_reading_order() {
    let mut tracker = RoiLineTracker::new(roi().multi_line.unwrap(), 0.85);
    let raw = vec![
        line(SECOND, 80.0, 0.99),
        line("XYZABCDE", 50.0, 0.99),
        line(FIRST, 20.0, 0.99),
    ];
    assert!(
        emit(&mut tracker, raw.clone()).is_empty(),
        "short rows need confirmation"
    );
    assert_eq!(
        resolved(&emit(&mut tracker, raw.clone())),
        ["first", "second"]
    );
    assert!(
        emit(&mut tracker, raw).is_empty(),
        "unchanged captions must stay held"
    );
}

#[test]
fn a_short_caption_remains_matchable_beside_foreign_text() {
    let mut tracker = RoiLineTracker::new(roi().multi_line.unwrap(), 0.85);
    let frame = vec![line("Tak.", 20.0, 0.99), line("XYZABCDE", 50.0, 0.99)];
    assert!(
        emit(&mut tracker, frame.clone()).is_empty(),
        "short captions need confirmation"
    );
    let runs = emit(&mut tracker, frame);
    assert_eq!(resolved(&runs), ["short"]);
}

#[test]
fn rejected_caption_text_cannot_reach_the_pack_matcher() {
    let mut tracker = RoiLineTracker::new(roi().multi_line.unwrap(), 0.85);
    let frame = vec![
        line(FIRST, 20.0, 0.2),
        line("XYZABCDE", 50.0, 0.99),
        line(SECOND, 80.0, 0.99),
    ];
    assert!(
        emit(&mut tracker, frame.clone()).is_empty(),
        "short rows need confirmation"
    );
    let runs = emit(&mut tracker, frame);
    assert_eq!(resolved(&runs), ["second"]);
}
