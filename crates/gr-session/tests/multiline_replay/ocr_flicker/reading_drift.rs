use super::*;

const QUESTION: &str = "Co? Wróciłeś skąd?";

fn drifting_readings(following: &[&[&str]]) -> Vec<DetectedSubtitle> {
    // Consecutive OCR frames from the reported replay: the penultimate
    // reading is too damaged to resolve, then recognition corrects itself.
    let mut frames: Vec<&[&str]> = vec![
        &["Co? Wrócites skąd?"],
        &["Co? Wróciteś skad?"],
        &["Co? Wrócites skąd?"],
        &["Co? Wróciteś skąd?"],
        &["Co? Wrócites skad?"],
        &[QUESTION],
    ];
    frames.extend_from_slice(following);
    detections(&frames)
}

#[tokio::test]
async fn correcting_a_drifting_ocr_reading_does_not_restart_the_clip() {
    let readings = drifting_readings(&[]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("question", QUESTION)], readings.clone(), mode).await;
        assert_eq!(played, ["question"], "{mode:?}");
    }
}

#[tokio::test]
async fn a_different_reply_after_ocr_drift_still_plays() {
    let reply = "Co? Wróciłeś stąd?";
    let readings = drifting_readings(&[&[reply]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(
            vec![entry("question", QUESTION), entry("reply", reply)],
            readings.clone(),
            mode,
        )
        .await;
        assert_eq!(played, ["question", "reply"], "{mode:?}");
    }
}

#[tokio::test]
async fn the_same_question_after_confirmed_disappearance_plays_again() {
    let readings = drifting_readings(&[&[], &[], &[], &[], &[], &[], &[QUESTION]]);
    for mode in [MatchingMode::StartsWith, MatchingMode::WholeText] {
        let played = play_all(vec![entry("question", QUESTION)], readings.clone(), mode).await;
        assert_eq!(played, ["question", "question"], "{mode:?}");
    }
}
