use super::*;

const LONG_A: &str = "Otwórz szeroko bramę i zaczekaj na pozostałych żołnierzy.";
const LONG_B: &str = "Musimy szybko wracać do domu zanim zapadnie ciemność.";

#[tokio::test]
async fn grouped_and_separate_readings_do_not_replay_the_second_speaker() {
    let a = Arc::new(());
    let b = Arc::new(());
    let played = play_all(
        vec![entry("a", LONG_A), entry("b", LONG_B)],
        vec![
            tracked(
                &[LONG_A, "Musimy szybko wracać"],
                &[a.clone(), b.clone()],
                true,
            ),
            tracked(
                &["Musimy szybko wracać do domu"],
                std::slice::from_ref(&b),
                false,
            ),
            tracked(
                &[LONG_A, "Musimy szybko wracać do domu"],
                &[a, b.clone()],
                false,
            ),
            tracked(&[LONG_B], &[b], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn growing_speakers_play_once_each_in_reading_order() {
    let a = Arc::new(());
    let b = Arc::new(());
    let played = play_all(
        vec![entry("a", LONG_A), entry("b", LONG_B)],
        vec![
            tracked(
                &["Otwórz szeroko bramę", "Musimy szybko wracać"],
                &[a.clone(), b.clone()],
                true,
            ),
            tracked(
                &[
                    "Otwórz szeroko bramę i zaczekaj",
                    "Musimy szybko wracać do domu",
                ],
                &[a.clone(), b.clone()],
                false,
            ),
            tracked(&[LONG_A, LONG_B], &[a, b], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn interleaved_growth_does_not_replay_either_speaker() {
    let a = Arc::new(());
    let b = Arc::new(());
    let played = play_all(
        vec![entry("a", LONG_A), entry("b", LONG_B)],
        vec![
            tracked(&["Otwórz szeroko bramę"], std::slice::from_ref(&a), true),
            tracked(&["Musimy szybko wracać"], std::slice::from_ref(&b), true),
            tracked(&[LONG_A], &[a], false),
            tracked(&[LONG_B], &[b], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn a_wrapped_growing_utterance_does_not_hide_the_reply() {
    let a = Arc::new(());
    let tail = Arc::new(());
    let b = Arc::new(());
    let played = play_all(
        vec![entry("a", LONG_A), entry("b", LONG_B)],
        vec![
            tracked(&["Otwórz szeroko bramę"], std::slice::from_ref(&a), true),
            tracked(
                &[
                    "Otwórz szeroko bramę",
                    "i zaczekaj na pozostałych żołnierzy.",
                    "Musimy szybko wracać",
                ],
                &[a, tail.clone(), b.clone()],
                false,
            ),
            tracked(&["i zaczekaj na pozostałych żołnierzy."], &[tail], false),
            tracked(&[LONG_B], &[b], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn identical_lines_on_new_lifetimes_are_not_continuations() {
    let played = play_all(
        vec![entry("hello", "cześć!")],
        vec![
            tracked(&["cześć!", "cześć!"], &[Arc::new(()), Arc::new(())], true),
            tracked(&["cześć!"], &[Arc::new(())], true),
            tracked(&["cześć!"], &[Arc::new(())], true),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["hello", "hello", "hello", "hello"]);
}
