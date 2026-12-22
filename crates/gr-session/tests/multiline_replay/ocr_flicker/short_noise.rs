use super::*;

mod boundaries;
mod exact_tail;
mod repeated_tail;

fn short_detections(frames: &[&[(&str, f32)]]) -> Vec<DetectedSubtitle> {
    let mut tracker = RoiLineTracker::new(MultiLineTracking::default(), 0.85);
    frames
        .iter()
        .flat_map(|frame| {
            let lines: Vec<_> = frame
                .iter()
                .enumerate()
                .map(|(row, (text, confidence))| {
                    let mut line = OcrTextLine::new(*text, *confidence);
                    line.bbox = Some([100.0, row as f64 * 80.0, 260.0, row as f64 * 80.0 + 70.0]);
                    line
                })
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
async fn repeated_glyph_flicker_does_not_play_a_shorter_pack_entry() {
    for frames in [
        vec![
            &[("Takkk.", 0.98)][..],
            &[("Takkk..", 0.975)],
            &[("Tak...", 0.965)],
            &[("Takkk..", 0.975)],
        ],
        vec![
            &[("Tak..", 0.865)][..],
            &[("Takkk...", 0.995)],
            &[("Tak...", 0.962)],
            &[("Takkk..", 0.963)],
            &[("Takkk.", 0.997)],
        ],
    ] {
        let readings = short_detections(&frames);
        for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
            let played = play_all(
                vec![entry("long", "Takkk…"), entry("short", "Tak.")],
                readings.clone(),
                mode,
            )
            .await;
            assert_eq!(played, ["long"], "{mode:?}");
        }
    }
}

#[tokio::test]
async fn confirmed_identical_greetings_on_separate_rows_both_play() {
    let readings = short_detections(&[
        &[("Hello.", 0.99), ("Hello.", 0.99)],
        &[("Hello.", 0.99), ("Hello.", 0.99)],
    ]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        assert_eq!(
            play_all(vec![entry("hello", "Hello.")], readings.clone(), mode).await,
            ["hello", "hello"]
        );
    }
}

#[tokio::test]
async fn a_short_caption_visible_for_one_capture_still_plays() {
    let readings = short_detections(&[&[("Hello.", 0.99)], &[]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        assert_eq!(
            play_all(vec![entry("hello", "Hello.")], readings.clone(), mode).await,
            ["hello"]
        );
    }
}

#[tokio::test]
async fn a_noisy_last_word_of_an_unfinished_utterance_does_not_play_a_decoy() {
    let text = "Naprawdę? Zabawne, nigdy wcześniej go nie widziałem…";
    let readings = detections(&[
        &["Naprawde? Zabawne, nigdy wcześniej go nie"],
        &["widziatem.."],
        &["widziatem."],
        &["widziałem..."],
    ]);
    let played = play_all(
        vec![entry("utterance", text), entry("decoy", "Widziałem.")],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance"]);
}

#[tokio::test]
async fn a_question_and_its_quote_back_still_play_when_confirmation_overlaps() {
    let readings = short_detections(&[&[("Hello?", 0.99)], &[("\"Hello?\".", 0.99)], &[]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("question", "Hello?"), entry("quote", "\"Hello?\".")],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["question", "quote"]);
    }
}

#[tokio::test]
async fn a_clean_short_reply_matching_a_pending_tail_still_plays() {
    let text = "Naprawdę? Zabawne, nigdy wcześniej go nie widziałem…";
    let readings = detections(&[
        &["Naprawdę? Zabawne, nigdy wcześniej go nie"],
        &["Widziałem."],
    ]);
    let played = play_all(
        vec![entry("utterance", text), entry("reply", "Widziałem.")],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance", "reply"]);
}
