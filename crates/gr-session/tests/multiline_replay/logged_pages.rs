use super::*;

const ARTEM: &str =
    "Dość! „Artem to, Artem tamto”. Jak zdarta płyta! Gdyby nie chłopaki, byłabyś już wdową!";
const HEAD: &str = "Dość!Artem to, Artem tamto\"... Jak zdarta płyta!";
const TAIL: &str = "Gdyby nie chłopaki, byłabyś już wdowa!";
const SCARS: &str = "Z drogi, panowie! Zróbcie miejsce! Artem! Jeszcze kilka blizn, a nie będziesz mógł się opędzić od kobiet! A propos, gdzie się";
const SCARS_HEAD: &str = "Z drogi, panowie! Zróbcie miejsce! Artem! Jeszcze";
const SCARS_TAIL: &str = "kilka blizn, a nie będziesz mógł się opędzić od kobiet! A propos,";

#[tokio::test]
async fn logged_noisy_wrap_does_not_restart_artem_clip() {
    let previous = [Arc::new(()), Arc::new(())];
    let head = Arc::new(());
    let tail = Arc::new(());
    let played = play_all(
        vec![
            entry(
                "5289",
                "Dlaczego nie? Jak dotąd udawało nam się w ten sposób przeżyć!",
            ),
            entry("15087", ARTEM),
        ],
        vec![
            tracked(
                &[
                    "Dlaczego nie? Jak dotad udawało nam sie w ten",
                    "sposób przeżyć!",
                ],
                &previous,
                true,
            ),
            tracked(&[HEAD], std::slice::from_ref(&head), true),
            tracked(
                &["Goviy nie cillopaki. bylabys juz wdowa"],
                std::slice::from_ref(&tail),
                true,
            ),
            tracked(
                &[
                    "Dlaczego nie? Jik dotad udawalo nam sie w len",
                    "sposób przeżyć!",
                    "Dość! Artem to, Artem tamto\"... Jak zdarta płyta!",
                    TAIL,
                ],
                &[previous[0].clone(), previous[1].clone(), head, tail.clone()],
                false,
            ),
            tracked(&["Gdyby nie chłopaki, byłabyś już wdową!"], &[tail], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["5289", "15087"]);
}

#[tokio::test]
async fn logged_new_page_does_not_restart_scars_clip_after_another_speaker() {
    let tail = Arc::new(());
    let played = play_all(
        vec![entry("16282", SCARS), entry("other", A)],
        vec![
            tracked(&[SCARS_HEAD], &[Arc::new(())], true),
            tracked(&[A], &[Arc::new(())], true),
            tracked(&[SCARS_TAIL], std::slice::from_ref(&tail), true),
            tracked(&[SCARS_TAIL.trim_end_matches(',')], &[tail], false),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["16282", "other"]);
}

#[tokio::test]
async fn a_fresh_repeat_of_the_same_opening_still_plays() {
    let played = play_all(
        vec![entry("16282", SCARS)],
        vec![
            tracked(&[SCARS_HEAD], &[Arc::new(())], true),
            tracked(&[SCARS_TAIL], &[Arc::new(())], true),
            tracked(&[SCARS_HEAD], &[Arc::new(())], true),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["16282", "16282"]);
}

#[tokio::test]
async fn partial_progress_does_not_cross_rois() {
    let mut head = tracked(&[SCARS_HEAD], &[Arc::new(())], true);
    head.roi_name = Some("first".into());
    let mut tail = tracked(&[SCARS_TAIL], &[Arc::new(())], true);
    tail.roi_name = Some("second".into());
    let played = play_all(
        vec![entry("16282", SCARS)],
        vec![head, tail],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["16282", "16282"]);
}
