use super::*;

// The final page is also contained in a shorter unrelated pack entry.
const LONG: &str = "Pomóż przenieść wszystkie ciężkie skrzynie do magazynu. Potem sprawdź wiadomości od strażników. Na końcu zaczekaj przy bramie.";
const SHORT: &str = "Stój przy bramie i obserwuj wszystkie przejścia. Czekaj na zmianę warty.";

fn pack() -> Vec<SubtitleEntry> {
    vec![entry("decoy", SHORT), entry("paged", LONG)]
}

fn pages() -> Vec<DetectedSubtitle> {
    [
        "Pomóż przenieść wszystkie ciężkie skrzynie",
        "do magazynu. Potem sprawdź wiadomości od strażników.",
        "Na końcu zaczekaj",
    ]
    .into_iter()
    .map(|page| tracked(&[page], &[Arc::new(())], true))
    .collect()
}

#[tokio::test]
async fn last_page_that_is_also_inside_another_entry_continues_the_playing_line() {
    let tail = Arc::new(());
    let mut detections = pages();
    detections.push(tracked(
        &["przy bramie."],
        std::slice::from_ref(&tail),
        true,
    ));
    // Recognition flicker on the same visual line must not surface it either.
    detections.push(tracked(&["przy bramie"], &[tail], false));
    let played = play_all(pack(), detections, MatchingMode::StartsWith).await;
    assert_eq!(played, ["paged"]);
}

#[tokio::test]
async fn the_same_words_with_nothing_playing_still_play_their_own_entry() {
    let played = play_all(
        pack(),
        vec![tracked(&["przy bramie."], &[Arc::new(())], true)],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["decoy"]);
}

#[tokio::test]
async fn a_full_line_after_the_long_one_is_not_swallowed() {
    let mut detections = pages();
    detections.push(tracked(&["przy bramie."], &[Arc::new(())], true));
    detections.push(tracked(&[SHORT], &[Arc::new(())], true));
    let played = play_all(pack(), detections, MatchingMode::StartsWith).await;
    assert_eq!(played, ["paged", "decoy"]);
}

#[tokio::test]
async fn an_earlier_reading_of_the_decoy_does_not_block_the_playing_lines_claim() {
    let mut detections = vec![
        tracked(&[SHORT], &[Arc::new(())], true),
        tracked(&["Czekaj na zmianę warty."], &[Arc::new(())], true),
    ];
    detections.extend(pages());
    detections.push(tracked(&["przy bramie."], &[Arc::new(())], true));
    let played = play_all(pack(), detections, MatchingMode::StartsWith).await;
    assert_eq!(played, ["decoy", "paged"]);
}
