use super::*;

#[test]
fn repeated_words_are_distinguished_by_the_page_window() {
    let utterance = "Rany, to niesamowite – dziwne, ale niesamowite!";
    let frontier = normalize("Rany, to niesamowite – dziwne, ale")
        .chars()
        .count();
    let earlier = subtitle_phrase_range_in("niesamowite!", utterance, 0..frontier).unwrap();
    let tail = subtitle_phrase_range_in("niesamowite!", utterance, frontier..usize::MAX).unwrap();
    assert!(earlier.end < frontier);
    assert_eq!(tail, frontier + 1..normalize(utterance).chars().count());
}

#[test]
fn unicode_offsets_count_normalized_characters_instead_of_bytes() {
    assert_eq!(
        subtitle_phrase_range_in("już", "Już – już!", 4..7),
        Some(4..7)
    );
}

#[test]
fn a_match_cannot_escape_either_end_of_the_search_window() {
    assert_eq!(
        subtitle_phrase_range_in("hello", "Hello. Goodbye.", 6..usize::MAX),
        None
    );
    assert_eq!(
        subtitle_phrase_range_in("goodbye", "Hello. Goodbye.", 0..5),
        None
    );
}

#[test]
fn empty_and_invalid_windows_have_no_phrase() {
    let start = 5;
    let end = 2;
    for window in [5..5, 100..usize::MAX, start..end] {
        assert_eq!(subtitle_phrase_range_in("hello", "Hello.", window), None);
    }
    assert_eq!(subtitle_phrase_range_in("", "Hello.", 0..usize::MAX), None);
    assert_eq!(subtitle_phrase_range_in("hello", "", 0..usize::MAX), None);
}

#[test]
fn characters_inside_a_word_are_not_a_phrase() {
    for (phrase, utterance) in [
        ("nie", "wybornie"),
        ("wybor", "wybornie"),
        ("bor", "wybornie"),
    ] {
        assert_eq!(
            subtitle_phrase_range_in(phrase, utterance, 0..usize::MAX),
            None
        );
    }
}

#[test]
fn clipping_a_window_through_a_word_does_not_create_a_word_boundary() {
    assert_eq!(subtitle_phrase_range_in("nie", "wybornie", 5..8), None);
    assert_eq!(subtitle_phrase_range_in("wybor", "wybornie", 0..5), None);
}

#[test]
fn complete_phrases_follow_the_existing_normalization_rules() {
    assert_eq!(
        subtitle_phrase_range_in("JUŻ – czas!", "Tak. Już, czas. Koniec.", 4..usize::MAX),
        Some(4..12)
    );
}
