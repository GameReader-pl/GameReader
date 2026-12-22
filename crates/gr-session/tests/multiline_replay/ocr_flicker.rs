use super::*;
use gr_core::MultiLineTracking;
use gr_ocr::{OcrTextLine, RoiLineTracker};

mod reading_drift;
mod short_noise;

fn detections(frames: &[&[&str]]) -> Vec<DetectedSubtitle> {
    let mut tracker = RoiLineTracker::new(
        MultiLineTracking {
            coalesce_frames: 0,
            forget_frames: 5,
        },
        0.85,
    );
    frames
        .iter()
        .flat_map(|frame| {
            let lines: Vec<_> = frame
                .iter()
                .map(|text| OcrTextLine::new(*text, 0.99))
                .collect();
            tracker.observe(&lines).into_iter().map(|run| {
                let lines: Vec<_> = run.lines.iter().map(|line| line.text.as_str()).collect();
                let mut detected = tracked(&lines, &run.line_lifetimes, run.first_reading);
                detected.roi_name = Some("captions".into());
                detected
            })
        })
        .collect()
}

#[tokio::test]
async fn a_caption_that_briefly_loses_its_ending_does_not_restart_its_clip() {
    let text = "Ha! Przygotuję wszystkie dokumenty.";
    let readings = detections(&[
        &[text],
        &["Ha! Przygotuje wszystkie dokumenty."],
        &["Ha! Przygotuję wszystkie"],
        &[text],
    ]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("documents", text)], readings.clone(), mode).await;
        assert_eq!(played, ["documents"], "{mode:?}");
    }
}

#[tokio::test]
async fn punctuation_and_glyph_flicker_on_a_short_caption_do_not_replay() {
    let text = "Rób swoje.";
    let readings = detections(&[&["Rób s woje."], &[text], &[", Ráb swoje."], &[text]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("command", text)], readings.clone(), mode).await;
        assert_eq!(played, ["command"], "{mode:?}");
    }
}

#[tokio::test]
async fn a_different_pack_line_sharing_the_same_prefix_still_plays() {
    let long = "Otwórz wszystkie okna przed wyjściem.";
    let short = "Otwórz wszystkie okna.";
    let readings = detections(&[&[long], &[short]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("long", long), entry("short", short)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["long", "short"], "{mode:?}");
    }
}

#[tokio::test]
async fn identical_greetings_on_separate_lines_and_after_disappearance_all_play() {
    let readings = detections(&[
        &["Hello.", "Hello."],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &["Hello."],
    ]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("hello", "Hello.")], readings.clone(), mode).await;
        assert_eq!(played, ["hello", "hello", "hello"], "{mode:?}");
    }
}

#[tokio::test]
async fn punctuation_distinguishing_a_real_quote_back_still_reaches_playback() {
    let readings = detections(&[&["Hello?"], &["\"Hello?\"."]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("hello", "Hello?"), entry("quote", "\"Hello?\".")],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["hello", "quote"], "{mode:?}");
    }
}

#[tokio::test]
async fn a_left_clipped_caption_expanding_to_its_full_text_does_not_restart() {
    let text = "Centrum miejskiej informacji";
    let readings = detections(&[
        &["miejskiej informacji"],
        &[text],
        &["miejskiej informacji"],
        &[text],
    ]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("title", text)], readings.clone(), mode).await;
        assert_eq!(played, ["title"], "{mode:?}");
    }
}

#[tokio::test]
async fn a_real_reply_contained_in_the_previous_line_still_plays() {
    let long = "Otwórz bramę dla pozostałych żołnierzy.";
    let reply = "Pozostałych żołnierzy.";
    let readings = detections(&[&[long], &[reply]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("long", long), entry("reply", reply)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["long", "reply"], "{mode:?}");
    }
}

#[tokio::test]
async fn a_short_greeting_can_repeat_after_a_different_prefix_related_reply() {
    let short = "Dziękuję.";
    let long = "Dziękuję za pomoc.";
    let readings = detections(&[&[short], &[long], &[short]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("thanks", short), entry("reply", long)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["thanks", "reply", "thanks"], "{mode:?}");
    }
}
