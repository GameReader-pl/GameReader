use super::*;

const FIRST: &str = "Otwórz szeroko bramę i zaczekaj na posłańca.";
const SECOND: &str = "Zostań na posterunku, musimy przygotować miejsce dla gości.";

fn pack() -> Vec<SubtitleEntry> {
    vec![
        entry("short", "Tak."),
        entry("first", FIRST),
        entry("second", SECOND),
    ]
}

#[tokio::test]
async fn a_short_caption_with_a_foreign_line_plays_only_the_caption() {
    let played = play_all(
        pack(),
        vec![tracked(
            &["Tak.", "XYZABCDE"],
            &[Arc::new(()), Arc::new(())],
            true,
        )],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["short"]);
}

#[tokio::test]
async fn two_stacked_speakers_play_in_reading_order() {
    let played = play_all(
        pack(),
        vec![tracked(
            &[FIRST, SECOND],
            &[Arc::new(()), Arc::new(())],
            true,
        )],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["first", "second"]);
}

#[tokio::test]
async fn a_foreign_line_between_speakers_does_not_hide_either_reply() {
    let played = play_all(
        pack(),
        vec![tracked(
            &[
                FIRST,
                "XYZABCDE",
                "Zostan na posterunku, musimy przygotować miejsce dla gości.",
            ],
            &[Arc::new(()), Arc::new(()), Arc::new(())],
            true,
        )],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["first", "second"]);
}
