use super::*;

const ORIGINAL: &str = "Przymknij się, co?";
const QUOTED: &str = "„Przymknij się, co?”.";

fn pack() -> Vec<SubtitleEntry> {
    vec![
        entry("subtitle_133910", ORIGINAL),
        entry("subtitle_133911", QUOTED),
    ]
}

fn logged_readings(line: &Arc<()>) -> Vec<DetectedSubtitle> {
    // Session c7d47078: 15:40:55.603 through 15:40:58.220.
    [
        ORIGINAL,
        "Przymknij się, co?\".",
        "Przymknij się, co?\"",
        "Przymknij się, co?\".",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, text)| tracked(&[text], std::slice::from_ref(line), index == 0))
    .collect()
}

#[tokio::test]
async fn logged_quote_back_plays_each_speaker_once() {
    let line = Arc::new(());
    let played = play_all(pack(), logged_readings(&line), MatchingMode::WholeText).await;
    assert_eq!(played, ["subtitle_133910", "subtitle_133911"]);
}

#[tokio::test]
async fn quote_back_history_does_not_suppress_a_fresh_appearance() {
    let line = Arc::new(());
    let mut readings = logged_readings(&line);
    readings.push(tracked(&[ORIGINAL], &[Arc::new(())], true));
    let played = play_all(pack(), readings, MatchingMode::WholeText).await;
    assert_eq!(
        played,
        ["subtitle_133910", "subtitle_133911", "subtitle_133910"]
    );
}
