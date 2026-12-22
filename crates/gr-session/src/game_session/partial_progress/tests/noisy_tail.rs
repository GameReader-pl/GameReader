use super::*;

fn utterance() -> SegmentHit {
    SegmentHit {
        text: "Powiedziałem, że nigdy tego nie widziałem.".into(),
        ..hit("utterance")
    }
}

fn short() -> SegmentHit {
    SegmentHit {
        text: "Widziałem.".into(),
        score: 0.89,
        ..hit("short")
    }
}

#[test]
fn a_noisy_whole_entry_can_finish_the_next_word_of_an_unfinished_utterance() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(
        &detection("Powiedziałem, że nigdy tego nie"),
        &utterance(),
        now,
        false,
    );
    assert_eq!(
        progress.claim(&detection("widziatem.."), &short(), now, |_| false),
        Some(SubtitleId::new("utterance"))
    );
    let corrected = SegmentHit {
        score: 1.0,
        ..short()
    };
    assert_eq!(
        progress.claim(&detection("widziałem..."), &corrected, now, |id| id
            .as_str()
            == "utterance"),
        Some(SubtitleId::new("utterance"))
    );
    assert_eq!(
        progress.claim(&detection("Widziałem."), &corrected, now, |_| false),
        None,
        "a fresh lifetime still owns an exact short reply"
    );
}

#[test]
fn a_finished_utterance_does_not_claim_a_new_noisy_short_reply() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(&detection(&utterance().text), &utterance(), now, false);
    assert_eq!(
        progress.claim(&detection("widziatem.."), &short(), now, |_| false),
        None
    );
}

#[test]
fn a_noisy_short_reply_cannot_jump_over_unread_words() {
    let mut progress = PartialProgress::default();
    let now = Instant::now();
    progress.observe(
        &detection("Powiedziałem, że nigdy"),
        &utterance(),
        now,
        false,
    );
    assert_eq!(
        progress.claim(&detection("widziatem.."), &short(), now, |_| false),
        None
    );
}
