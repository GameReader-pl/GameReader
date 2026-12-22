use super::*;
use crate::{
    line_filter::filter_lines_by_gates, line_tracker::RoiLineTracker, settings::PipelineSettings,
};
use gr_core::{MultiLineTracking, RoiPreset};
use std::sync::Arc;

fn line(text: &str, bbox: [f64; 4]) -> OcrTextLine {
    OcrTextLine {
        bbox: Some(bbox),
        ..OcrTextLine::new(text, 0.98)
    }
}

#[test]
fn logged_anna_reading_keeps_identity_when_detector_splits_at_filtr() {
    let roi: RoiPreset = serde_json::from_value(serde_json::json!({
        "name": "subtitle-bottom", "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
        "preprocessing": [], "strip_speaker_prefix": true
    }))
    .unwrap();
    let settings = PipelineSettings::default();
    let mut tracker = RoiLineTracker::new(
        MultiLineTracking {
            coalesce_frames: 0,
            forget_frames: 5,
        },
        0.85,
    );
    let whole = filter_lines_by_gates(
        vec![line(
            "ANNA: No dalej, wymieniaj filtr! Mało ci czasu w lazarecie?",
            [0.0, 10.0, 600.0, 30.0],
        )],
        &settings,
        &roi,
        640,
    )
    .kept;
    let first = tracker.observe(&whole);
    let split = filter_lines_by_gates(
        vec![
            line(
                "filtr! Mato ci czasu w lazarecie?",
                [255.0, 9.0, 600.0, 29.0],
            ),
            line("ANNA: No dalej, wymieniaj", [0.0, 10.0, 250.0, 30.0]),
        ],
        &settings,
        &roi,
        640,
    )
    .kept;
    assert_eq!(split.len(), 1);
    assert_eq!(
        split[0].text,
        "No dalej, wymieniaj filtr! Mato ci czasu w lazarecie?"
    );
    let reread = tracker.observe(&split);
    assert!(!reread[0].first_reading);
    assert!(Arc::ptr_eq(
        &first[0].line_lifetimes[0],
        &reread[0].line_lifetimes[0]
    ));
}

#[test]
fn vertically_separate_speaker_lines_stay_separate() {
    let mut lines = vec![
        line("cześć!", [0.0, 0.0, 100.0, 20.0]),
        line("cześć!", [0.0, 25.0, 100.0, 45.0]),
    ];
    merge(&mut lines);
    assert_eq!(lines.len(), 2);
}

#[test]
fn lines_without_geometry_are_never_guessed_to_be_fragments() {
    let mut lines = vec![
        OcrTextLine::new("cześć!", 0.9),
        OcrTextLine::new("cześć!", 0.9),
    ];
    merge(&mut lines);
    assert_eq!(lines.len(), 2);
}

#[test]
fn three_jittered_fragments_keep_left_to_right_order() {
    let mut lines = vec![
        line("trzeci", [210.0, 9.0, 300.0, 29.0]),
        line("pierwszy", [0.0, 10.0, 100.0, 30.0]),
        line("drugi", [105.0, 11.0, 200.0, 31.0]),
    ];
    merge(&mut lines);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "pierwszy drugi trzeci");
    assert_eq!(lines[0].bbox, Some([0.0, 9.0, 300.0, 31.0]));
}
