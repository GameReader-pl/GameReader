use super::*;

mod hud_lines;
mod joined_pages;
mod logged_pages;
mod ocr_flicker;
mod quote_back;
mod starts_with;
mod tail_fragment;

const A: &str = "Wszystko w porządku?";
const B: &str = "Tak, tylko mnie uderzył.";
const C: &str = "Hej, co to za gość się na nas gapi?";

#[tokio::test]
async fn a_known_utterance_with_a_new_visual_fragment_does_not_replay() {
    let known = Arc::new(());
    let fragment = Arc::new(());
    let text = "No dalej, wymieniaj filtr! Mało ci czasu w lazarecie?";
    let mut split = tracked(
        &["No dalej, wymieniaj", "Mato ci czasu w lazarecie?"],
        &[known.clone(), fragment.clone()],
        false,
    );
    // Exact stripped/restored readings in the supplied session log.
    split.text_unstripped =
        Some("ANNA: No dalej, wymieniaj filtr! Mato ci czasu w lazarecie?".into());
    let played = play_all(
        vec![entry("output1 (21735)", text)],
        vec![
            tracked(&[text], std::slice::from_ref(&known), true),
            split,
            // The newly discovered fragment is now the only one re-read. It must
            // inherit the resolved utterance even though the previous read was suppressed.
            tracked(&[text], &[fragment], false),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["output1 (21735)"]);
}

#[tokio::test]
async fn identical_greetings_on_two_visual_lines_both_play() {
    let played = play_all(
        vec![entry("hello", "cześć!")],
        vec![tracked(
            &["cześć!", "cześć!"],
            &[Arc::new(()), Arc::new(())],
            true,
        )],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["hello", "hello"]);
}

#[tokio::test]
async fn two_speakers_saying_the_same_greeting_both_play() {
    let played = play_all(
        vec![entry("hello", "cześć!")],
        vec![
            tracked(&["cześć!"], &[Arc::new(())], true),
            tracked(&["cześć!"], &[Arc::new(())], true),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["hello", "hello"]);
}

fn tracked(lines: &[&str], lifetimes: &[Arc<()>], first: bool) -> DetectedSubtitle {
    DetectedSubtitle {
        line_lifetimes: lifetimes.to_vec(),
        first_reading: first,
        ..detected_lines(lines)
    }
}

#[tokio::test]
async fn moving_line_reread_after_another_speaker_does_not_replay() {
    let a = Arc::new(());
    let b = Arc::new(());
    let c = Arc::new(());
    let played = play_all(
        vec![entry("a", A), entry("b", B), entry("c", C)],
        vec![
            tracked(&[A, B], &[a, b.clone()], true),
            tracked(&[C], &[c], true),
            tracked(&["Tak, tylko mnie uderzyl."], &[b], false),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["a", "b", "c"]);
}

#[tokio::test]
async fn both_speakers_reread_together_do_not_replay() {
    let lifetimes = [Arc::new(()), Arc::new(())];
    let played = play_all(
        vec![entry("a", A), entry("b", B)],
        vec![
            tracked(&[A, B], &lifetimes, true),
            tracked(&[A, B], &lifetimes, false),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn new_line_in_a_reread_run_still_plays_even_if_it_played_before() {
    let a = Arc::new(());
    let played = play_all(
        vec![entry("a", A), entry("b", B)],
        vec![
            tracked(&[B], &[Arc::new(())], true),
            tracked(&[A], std::slice::from_ref(&a), true),
            tracked(&[A, B], &[a, Arc::new(())], false),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["b", "a", "b"]);
}

#[tokio::test]
async fn changed_pack_entry_in_the_same_lifetime_still_plays() {
    let line = Arc::new(());
    let played = play_all(
        vec![entry("a", A), entry("b", B)],
        vec![
            tracked(&[A], std::slice::from_ref(&line), true),
            tracked(&[B], &[line], false),
        ],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}
