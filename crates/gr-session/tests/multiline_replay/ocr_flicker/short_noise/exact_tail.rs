use super::*;

const UTTERANCE: &str =
    "Dla niej jestem tym samym facetem, co zawsze. Znaczy tamtym facetem. Tym. Nieważne.";
const OPENING: &str = "Dla niej jestem tym samym facetem, co";
const MIDDLE: &str = "zawsze. Znaczy tamtym facetem. Tym.";

#[tokio::test]
async fn an_exact_short_entry_at_the_end_of_proven_pages_does_not_play_twice() {
    let readings = short_detections(&[
        &[(OPENING, 0.99)],
        &[(MIDDLE, 0.97)],
        &[("zawsze.Znaczy tamtym facetem. Tym.", 0.99)],
        &[("zawsze. Znaczy tamtym facetem. Tym,", 0.97)],
        &[("zawsze. Znaczy tamtym facetem.Tym.", 0.99)],
        &[("Nieważne.", 0.99)],
        &[("Nieważne.", 0.99)],
        &[("Nieważne", 0.98)],
        &[("Nieważne", 0.98)],
    ]);
    let played = play_all(
        vec![
            entry("utterance", UTTERANCE),
            entry("standalone", "Nieważne."),
        ],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance"]);
}

#[tokio::test]
async fn an_exact_tail_can_be_spoken_again_as_a_fresh_reply() {
    let readings = short_detections(&[
        &[(OPENING, 0.99)],
        &[(MIDDLE, 0.99)],
        &[("Nieważne.", 0.99)],
        &[("Nieważne.", 0.99)],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[("Nieważne.", 0.99)],
        &[("Nieważne.", 0.99)],
    ]);
    let played = play_all(
        vec![
            entry("utterance", UTTERANCE),
            entry("standalone", "Nieważne."),
        ],
        readings,
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["utterance", "standalone"]);
}
