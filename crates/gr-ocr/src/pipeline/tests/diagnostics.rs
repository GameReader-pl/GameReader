//! The dev preview's per-frame "why": which stage decided the frame and the
//! verdict on every detected line.

use super::*;
use crate::preview_diagnostics::{FrameVerdict, LineVerdict};

fn diagnose(p: &mut OcrPipeline, roi: &RoiPreset, image: &DynamicImage) -> RecognizeOutcome {
    let mut images = PreviewImages::default();
    p.recognize_one_with_timings(roi, image, Some(&mut images))
        .unwrap()
}

fn read(p: &mut OcrPipeline, text: &str) {
    // A fresh gate state forces recognition, as a changed frame would.
    p.gate_state.clear();
    p.recognizer = Box::new(MockRecognizer::new(vec![RecognizedText {
        text: text.to_owned(),
        confidence: 0.9,
    }]));
}

#[test]
fn a_signal_mask_drop_is_reported_with_its_figures() {
    let mut p = pipeline_for_lines(vec![OcrTextLine::new("hello world", 0.9)]);
    let out = diagnose(&mut p, &white_signal_roi("a"), &black_image());
    assert_eq!(out.diagnostics.verdict, FrameVerdict::SignalMask);
    let evaluation = out
        .signal_evaluation
        .expect("signal figures for the preview");
    assert_eq!(
        evaluation.verdict,
        crate::signal_mask::SignalVerdict::BelowFloor
    );
}

#[test]
fn an_empty_detection_is_reported() {
    let mut p = OcrPipeline::new(
        Box::new(MockDetector::new(Vec::new())),
        Box::new(MockRecognizer::new(Vec::new())),
        PipelineSettings::default(),
    );
    let out = diagnose(&mut p, &simple_roi("a"), &white_image());
    assert_eq!(out.diagnostics.verdict, FrameVerdict::NoTextDetected);
    assert!(out.diagnostics.lines.is_empty());
}

#[test]
fn every_line_carries_the_gate_and_threshold_that_decided_it() {
    let mut p = pipeline_for_lines(vec![
        OcrTextLine::new("a", 0.9),
        OcrTextLine::new("ledwo czytelne", 0.1),
        OcrTextLine::new("hello world", 0.9),
    ]);
    let out = diagnose(&mut p, &simple_roi("a"), &white_image());
    let verdict_of = |text: &str| {
        out.diagnostics
            .lines
            .iter()
            .find(|l| l.text == text)
            .map(|l| l.verdict)
            .unwrap_or_else(|| panic!("no diagnostic for {text:?}"))
    };
    assert_eq!(verdict_of("a"), LineVerdict::TooShort { chars: 1, min: 2 });
    assert_eq!(
        verdict_of("ledwo czytelne"),
        LineVerdict::LowConfidence { threshold: 0.5 }
    );
    assert_eq!(verdict_of("hello world"), LineVerdict::Kept);
}

#[test]
fn a_frame_whose_lines_all_fail_says_so() {
    let mut p = pipeline_for_lines(vec![OcrTextLine::new("ledwo", 0.1)]);
    let out = diagnose(&mut p, &simple_roi("a"), &white_image());
    assert_eq!(out.diagnostics.verdict, FrameVerdict::AllLinesRejected);
}

#[test]
fn confirmation_progress_then_emission_then_already_emitted() {
    // `pipeline_for_lines` pins `stable_frames = 1`: two frames to confirm.
    let mut p = pipeline_for_lines(vec![OcrTextLine::new("hello world", 0.9)]);
    let roi = simple_roi("a");
    let first = diagnose(&mut p, &roi, &white_image());
    assert_eq!(
        first.diagnostics.verdict,
        FrameVerdict::AwaitingConfirmation { seen: 1, needed: 2 }
    );
    read(&mut p, "hello world");
    let second = diagnose(&mut p, &roi, &white_image());
    assert_eq!(
        second.diagnostics.verdict,
        FrameVerdict::Emitted { count: 1 }
    );
    read(&mut p, "hello world");
    let third = diagnose(&mut p, &roi, &white_image());
    assert_eq!(third.diagnostics.verdict, FrameVerdict::AlreadyEmitted);
}

#[test]
fn a_replayed_reading_reports_the_previous_line_verdicts() {
    let mut p = pipeline_for_lines(vec![OcrTextLine::new("hello world", 0.9)]);
    let roi = simple_roi("a");
    let first = diagnose(&mut p, &roi, &white_image());
    let again = diagnose(&mut p, &roi, &white_image());
    assert!(again.diagnostics.recognition_replayed);
    assert_eq!(again.diagnostics.lines, first.diagnostics.lines);
}

#[test]
fn a_reading_back_inside_the_merge_window_is_a_duplicate() {
    let (mut p, _) = pipeline_counting("pierwsza kwestia", 0);
    let roi = simple_roi("a");
    let first = diagnose(&mut p, &roi, &white_image());
    assert_eq!(
        first.diagnostics.verdict,
        FrameVerdict::Emitted { count: 1 }
    );
    read(&mut p, "zupelnie inna kwestia");
    let second = diagnose(&mut p, &roi, &white_image());
    assert_eq!(
        second.diagnostics.verdict,
        FrameVerdict::Emitted { count: 1 }
    );
    read(&mut p, "pierwsza kwestia");
    let third = diagnose(&mut p, &roi, &white_image());
    assert_eq!(
        third.diagnostics.verdict,
        FrameVerdict::Duplicate { window_ms: 2_000 }
    );
}

#[test]
fn the_production_wrapper_skips_line_diagnostics() {
    let mut p = pipeline_for_lines(vec![OcrTextLine::new("a", 0.9)]);
    let out = p
        .recognize_one_with_timings(&simple_roi("a"), &white_image(), None)
        .unwrap();
    assert_eq!(out.diagnostics.verdict, FrameVerdict::AllLinesRejected);
    assert!(out.diagnostics.lines.is_empty());
    assert!(out.signal_evaluation.is_none());
}
