use super::*;

const UTTERANCE: &str = "Rany, to niesamowite – dziwne, ale niesamowite!";
const OPENING: &str = "Rany, to niesamowite - dziwne, ale";

#[tokio::test]
async fn a_repeated_word_on_the_final_page_does_not_play_a_standalone_clip() {
    let readings = short_detections(&[
        &[(OPENING, 0.975)],
        &[(OPENING, 0.982)],
        &[(OPENING, 0.975)],
        &[("niesamowite!", 0.999)],
        &[("niesamowite!", 0.999)],
    ]);
    let played = play_all(
        vec![
            entry("utterance", UTTERANCE),
            entry("standalone", "Niesamowite!"),
        ],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance"]);
}

#[tokio::test]
async fn a_repeated_final_word_still_allows_a_fresh_independent_reply() {
    let readings = short_detections(&[
        &[(OPENING, 0.99)],
        &[("niesamowite!", 0.99)],
        &[("niesamowite!", 0.99)],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[("Niesamowite!", 0.99)],
        &[("Niesamowite!", 0.99)],
    ]);
    let played = play_all(
        vec![
            entry("utterance", UTTERANCE),
            entry("standalone", "Niesamowite!"),
        ],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance", "standalone"]);
}

#[tokio::test]
async fn punctuation_flicker_on_a_claimed_repeated_tail_stays_with_the_utterance() {
    let readings = short_detections(&[
        &[(OPENING, 0.99)],
        &[("niesamowite!", 0.99)],
        &[("niesamowite!", 0.99)],
        &[("niesamowite", 0.99)],
        &[("niesamowite", 0.99)],
        &[("Niesamowite!", 0.99)],
        &[("Niesamowite!", 0.99)],
    ]);
    let played = play_all(
        vec![
            entry("utterance", UTTERANCE),
            entry("standalone", "Niesamowite!"),
        ],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance"]);
}
