//! What the narrator says when OCR garbles a short caption.

use super::*;

fn entries() -> Vec<SubtitleEntry> {
    vec![
        entry("will_be", "Będą..."),
        entry("was", "Był."),
        entry("vanished", "...znikło."),
        entry("house", "Dom."),
    ]
}

fn reading(text: &str, first_reading: bool) -> DetectedSubtitle {
    DetectedSubtitle {
        first_reading,
        ..DetectedSubtitle::new(text.to_owned(), 1.0)
    }
}

#[tokio::test]
async fn garbled_captions_are_spoken_and_foreign_ones_are_not() {
    for matching in [MatchingMode::WholeText, MatchingMode::StartsWith] {
        let played = play_all(
            entries(),
            vec![
                reading("Beda", true),
                reading("Byt.", true),
                reading("znikto", true),
                reading("Tom.", true),
            ],
            matching,
        )
        .await;
        assert_eq!(played, ["will_be", "was", "vanished"], "{matching:?}");
    }
}

#[tokio::test]
async fn a_caption_whose_reading_flickers_is_spoken_once() {
    for matching in [MatchingMode::WholeText, MatchingMode::StartsWith] {
        let played = play_all(
            entries(),
            vec![
                reading("Beda", true),
                reading("Będą...", false),
                reading("Będa..", false),
            ],
            matching,
        )
        .await;
        assert_eq!(played, ["will_be"], "{matching:?}");
    }
}
