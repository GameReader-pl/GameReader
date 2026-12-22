use super::*;

#[tokio::test]
async fn punctuation_changing_with_glyph_counts_still_reaches_its_own_entry() {
    for (reply, reply_id) in [("Tak!", "reply"), ("\"Tak?\".", "quote")] {
        let readings = short_detections(&[
            &[("Takkk?", 0.99)],
            &[("Takkk?", 0.99)],
            &[(reply, 0.98)],
            &[(reply, 0.98)],
        ]);
        for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
            let played = play_all(
                vec![entry("question", "Takkk?"), entry(reply_id, reply)],
                readings.clone(),
                mode,
            )
            .await;
            assert_eq!(played, ["question", reply_id]);
        }
    }
}

#[tokio::test]
async fn a_one_capture_wrapped_caption_keeps_its_pending_lines_together() {
    for (first, second) in [
        ("Otwórz bramę.", "Już czas."),
        ("Otwórz wszystkie bramy.", "Już czas."),
    ] {
        let text = format!("{first} {second}");
        let readings = short_detections(&[&[(first, 0.99), (second, 0.99)], &[]]);
        for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
            let played = play_all(vec![entry("caption", &text)], readings.clone(), mode).await;
            assert_eq!(played, ["caption"], "{mode:?}: {text}");
        }
    }
}

#[tokio::test]
async fn independent_speakers_visible_once_still_play_in_order() {
    let first = "Otwórz wszystkie bramy.";
    let second = "Już czas.";
    let readings = short_detections(&[&[(first, 0.99), (second, 0.99)], &[]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("first", first), entry("second", second)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["first", "second"]);
    }
}

#[tokio::test]
async fn a_wrapped_question_and_its_reply_survive_overlapping_confirmation() {
    let first = "Otwórz wszystkie bramy.";
    let readings = short_detections(&[
        &[(first, 0.99), ("Hello?", 0.99)],
        &[(first, 0.99), ("\"Hello?\".", 0.99)],
        &[],
    ]);
    let question = format!("{first} Hello?");
    let quote = format!("{first} \"Hello?\".");
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("question", &question), entry("quote", &quote)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["question", "quote"]);
    }
}

#[tokio::test]
async fn replacing_both_wrapped_rows_preserves_each_complete_caption() {
    for (old_tail, new_tail) in [("Hello?", "\"Hello?\"."), ("Już czas.", "Dość już.")] {
        let old_top = "Otwórz wszystkie bramy.";
        let new_top = "Otwórz wszystkie bramki.";
        let readings = short_detections(&[
            &[(old_top, 0.99), (old_tail, 0.99)],
            &[(new_top, 0.99), (new_tail, 0.99)],
            &[(new_top, 0.99), (new_tail, 0.99)],
            &[],
        ]);
        let old = format!("{old_top} {old_tail}");
        let new = format!("{new_top} {new_tail}");
        let hybrid = format!("{new_top} {old_tail}");
        for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
            let played = play_all(
                vec![
                    entry("old", &old),
                    entry("new", &new),
                    entry("hybrid", &hybrid),
                ],
                readings.clone(),
                mode,
            )
            .await;
            assert_eq!(played, ["old", "new"], "{mode:?}: {old_tail}");
        }
    }
}
