use super::*;

#[tokio::test]
async fn joined_pages_with_foreign_trailing_text_play_the_line_once() {
    let opening = "Pozostań na posterunku i uważnie";
    let middle = "obserwuj drogę. Gdy przyjdzie posłaniec,";
    let tail = "zamknij bramę, potem wszyscy będziemy bezpieczni.";
    let text = format!("{opening} {middle} {tail}");
    let played = play_all(
        vec![entry("decoy", "Zamknij bramę!"), entry("paged", &text)],
        vec![
            detected(opening),
            detected(&format!("{middle} HUD ABCDE")),
            detected(&format!("{tail} XYZABCDE")),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["paged"]);
}

#[tokio::test]
async fn a_page_extending_a_shared_prefix_plays_the_complete_line_once() {
    let prefix = "Otwórz szeroko bramę i zaczekaj na posłańca.";
    let complete = format!("{prefix} Potem sprawdź wiadomość i zamknij drzwi.");
    let played = play_all(
        vec![entry("complete", &complete), entry("prefix", prefix)],
        vec![
            detected(&format!("{prefix} Potem sprawdź")),
            detected("wiadomość i zamknij drzwi."),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["complete"]);
}
