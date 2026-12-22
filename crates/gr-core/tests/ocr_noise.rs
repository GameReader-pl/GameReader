//! What the recognizer garbles must still find its line, and what it reads
//! correctly must never find somebody else's.

use std::time::{Duration, Instant};

use gr_core::{
    build_matcher, resolve_speaker_strip, segment_lines, segment_lines_starts_with,
    subtitle_fragment_range, DetectedSubtitle, MatchOutcome, MatchingMode, SubtitleEntry,
    SubtitleId, SubtitlesFile,
};

const THRESHOLD: f64 = 0.85;

/// A pack whose entry ids are the lines themselves.
fn pack(lines: &[&str]) -> SubtitlesFile {
    SubtitlesFile::from_entries(
        lines
            .iter()
            .map(|line| SubtitleEntry {
                id: SubtitleId::new((*line).to_owned()),
                text: (*line).to_owned(),
                texts: Default::default(),
            })
            .collect(),
    )
}

/// The same pack with over 255 distinct characters, which selects the wide index.
fn wide_pack(lines: &[&str]) -> SubtitlesFile {
    let filler: String = ('一'..).take(300).collect();
    let mut lines = lines.to_vec();
    lines.push(&filler);
    pack(&lines)
}

fn found<'a>(pack: &'a SubtitlesFile, reading: &str) -> Option<&'a str> {
    pack.find_by_text_fuzzy(reading, THRESHOLD)
        .map(|entry| entry.id.as_str())
}

const LINES: [&str; 16] = [
    "Będą...",
    "Był.",
    "...znikło.",
    "Działa!",
    "Słuchaj, stary.",
    "Gdzie jest piła?",
    "Żółć!",
    "Są.",
    "Idę!",
    "Co to?",
    "Mało czasu.",
    "Tak, już.",
    "Nie zadziałało.",
    "Źle się czuję.",
    "Mam 10 zł.",
    "Illusia śpi.",
];

#[test]
fn garbled_short_lines_still_find_their_entry() {
    for pack in [pack(&LINES), wide_pack(&LINES)] {
        for (reading, line) in [
            ("Beda", "Będą..."),
            ("Będa...", "Będą..."),
            ("BEDA", "Będą..."),
            ("Byt.", "Był."),
            ("Byl", "Był."),
            ("znikto", "...znikło."),
            (".…znikto.", "...znikło."),
            ("Dziata!", "Działa!"),
            ("Stuchaj stary", "Słuchaj, stary."),
            ("Gdzie jest pita?", "Gdzie jest piła?"),
            ("Zolc!", "Żółć!"),
            ("Sa", "Są."),
            ("ldę!", "Idę!"),
            ("Ide", "Idę!"),
            ("Coto?", "Co to?"),
            ("Mato czasu", "Mało czasu."),
            ("Takjuz", "Tak, już."),
            ("niezadziatato", "Nie zadziałało."),
            ("Zle sie czuje", "Źle się czuję."),
            ("Mam 1O zt", "Mam 10 zł."),
            ("lllusia spi", "Illusia śpi."),
            ("Tak , już .", "Tak, już."),
        ] {
            assert_eq!(found(&pack, reading), Some(line), "{reading}");
        }
    }
}

#[test]
fn a_different_word_is_not_a_garbled_one() {
    let cases: [(&str, &[&str]); 12] = [
        ("Dom.", &["Tom.", "Dam."]),
        ("Tak.", &["Jak?", "Ta."]),
        ("Lot.", &["Kot.", "Los."]),
        ("Być.", &["Był."]),
        ("Idą.", &["Idę."]),
        ("Masz.", &["Nasz."]),
        ("Cela.", &["Ceta."]),
        ("Mam 10.", &["Mam 20."]),
        ("Zostaw!", &["Zostaw go!"]),
        ("Masz.", &["A masz."]),
        ("To dla mnie.", &["To nie dla mnie."]),
        ("Gotowi?", &["Gotowe."]),
    ];
    for (reading, lines) in cases {
        assert_eq!(found(&pack(lines), reading), None, "{reading} vs {lines:?}");
    }
}

#[test]
fn a_long_line_with_another_word_in_it_is_another_line() {
    // All of these pass on similarity alone.
    let cases = [
        (
            "Były trzy czipy z danymi. Zgubiłam je.",
            "Były cztery czipy z danymi. Zgubiłam je.",
        ),
        (
            "Leon. Złap za drugą dźwignię.",
            "Heleno. Złap za drugą dźwignię.",
        ),
        (
            "Czas oddzielić agentów od dzieciarni! Tylko jedna osoba odleci!",
            "Czas oddzielić agentów od dzieciarni! Tylko jedna drużyna odleci!",
        ),
        (
            "To był na pewno twój brat z tamtej dużej wioski.",
            "To nie był na pewno twój brat z tamtej dużej wioski.",
        ),
        (
            "Spotkamy się o 10 przy moście.",
            "Spotkamy się o 11 przy moście.",
        ),
        ("Kod to 1 0 4 3 5.", "Kod to 1 0 4 5 5."),
        ("Co ty tutaj robisz?", "Co tutaj robisz?"),
    ];
    for (a, b) in cases {
        for (reading, line) in [(a, b), (b, a)] {
            assert_eq!(found(&pack(&[line]), reading), None, "{reading} vs {line}");
            assert_eq!(found(&wide_pack(&[line]), reading), None, "{reading}");
        }
    }
}

#[test]
fn letters_the_recognizer_really_confuses_do_not_lose_the_line() {
    // Readings the shipped model produced on rendered captions.
    for (reading, line) in [
        ("Chodź ze mnq.", "Chodź ze mną."),
        ("Sq.", "Są."),
        (
            "Czas zakończyć tve panowanie, Królu Zlodziei.",
            "Czas zakończyć twe panowanie, Królu Złodziei.",
        ),
        (
            "Stracifem tam wielu przyjacióf...",
            "Straciłem tam wielu przyjaciół...",
        ),
        ("Mogieś trafić do pudia.", "Mogłeś trafić do pudła."),
        (
            "Jak dhugo będziemy to robić?",
            "Jak długo będziemy to robić?",
        ),
        ("To naprawdeę łatwo.", "To naprawdę łatwo."),
        (
            "Mój... hmj... wałek do masażu.",
            "Mój... hm... wałek do masażu.",
        ),
        ("77720", "7 7 7 2 0"),
    ] {
        assert_eq!(found(&pack(&[line]), reading), Some(line), "{reading}");
    }
}

#[test]
fn starts_with_does_not_open_a_line_with_other_words() {
    // Each shares enough letters with the line's beginning to pass on
    // similarity alone.
    for (reading, line) in [
        (
            "Może się dogadamy.",
            "Ale możemy się dogadać! Grasz w pokera?",
        ),
        ("Widziałeś to?!", "Przewidziałem to!"),
        ("Czemu ja to pamiętam?", "Czemu ja to znam?"),
        (
            "Były trzy czipy z danymi.",
            "Były cztery czipy z danymi. Zgubiłam je.",
        ),
    ] {
        let lines = pack(&[line]);
        let hit = lines.find_starts_with_best(reading, THRESHOLD);
        assert!(hit.is_none(), "{reading} vs {line}: {hit:?}");
    }
    let long = "Były cztery czipy z danymi. Zgubiłam je, gdy się rozbiliśmy.";
    for reading in [
        "Byty cztery czipy z dan",
        "czipy z danymi. Zgubitam je, gdy sie",
    ] {
        let lines = pack(&[long]);
        let hit = lines.find_starts_with_best(reading, THRESHOLD);
        assert!(hit.is_some(), "{reading}");
    }
}

#[test]
fn a_box_the_detector_dropped_does_not_silence_a_long_line() {
    let line = "No dalej, wymieniaj filtr! Mało ci czasu w lazarecie?";
    let reading = "No dalej, wymieniaj Mato ci czasu w lazarecie?";
    assert_eq!(found(&pack(&[line]), reading), Some(line));

    let line = "11 lipca mieliśmy dokonać desantu nad południowym wybrzeżem Sycylii.";
    let reading = "lipca mieliśmy dokonać desantu nad południowym wybrzeżem Sycylii.";
    assert_eq!(found(&pack(&[line]), reading), Some(line));
}

#[test]
fn a_line_the_pack_spells_exactly_always_wins() {
    let pack = pack(&["Sąd.", "Sad.", "Był.", "Byt.", "Zrobię.", "Zrobie."]);
    for line in ["Sąd.", "Sad.", "Był.", "Byt.", "Zrobię.", "Zrobie."] {
        assert_eq!(found(&pack, line), Some(line));
    }
}

#[test]
fn the_most_plausible_slip_wins_over_an_unrelated_letter() {
    // Plain similarity ties here and would take the first entry.
    assert_eq!(
        found(&pack(&["Być tam.", "Był tam."]), "Byt tam."),
        Some("Był tam.")
    );
    assert_eq!(
        found(&pack(&["Morze.", "Może."]), "Moze"),
        Some("Może."),
        "a lost dot beats a lost letter"
    );
}

#[test]
fn an_undecidable_reading_stays_silent() {
    for pack in [
        pack(&["Niezłe.", "Nieźle."]),
        wide_pack(&["Niezłe.", "Nieźle."]),
    ] {
        assert_eq!(found(&pack, "Niezle."), None);
        assert_eq!(found(&pack, "Nieźle"), Some("Nieźle."));
    }
    // Lines that differ only in punctuation are one line for this purpose.
    let quoted = pack(&["Będą?", "Będą!"]);
    assert_eq!(found(&quoted, "Beda!"), Some("Będą!"));
    assert_eq!(found(&quoted, "Beda?"), Some("Będą?"));
}

#[test]
fn long_lines_past_a_machine_word_tolerate_every_lost_diacritic() {
    let line = "Żółty żołnierz wróci późną nocą, więc zamknij główną bramę i zgaś światło na całym dziedzińcu.";
    let reading = "Zotty zotnierz wroci pozna noca wiec zamknij gtowna brame izgas swiatto na catym dziedzincu";
    assert_eq!(found(&pack(&[line, "Żółty."]), reading), Some(line));
}

#[test]
fn every_matching_mode_plays_a_garbled_short_line_once() {
    let subtitles = pack(&["Ale.", "Będą...", "Ale będą."]);
    let tick = Duration::from_millis(250);
    for mode in [
        MatchingMode::WholeText,
        MatchingMode::StartsWith,
        MatchingMode::Typewriter {
            capture_interval: tick,
        },
    ] {
        for (readings, line) in [
            (["Beda", "Będą..."], "Będą..."),
            (["Ale beda", "Ale będą"], "Ale będą."),
        ] {
            let mut matcher = build_matcher(mode, THRESHOLD);
            let mut now = Instant::now();
            let mut matched = Vec::new();
            for reading in readings {
                let detected = DetectedSubtitle::new(reading.to_owned(), 1.0);
                let mut outcomes = vec![matcher.on_text(&subtitles, &detected, now).outcome];
                now += Duration::from_secs(1);
                outcomes.extend(
                    matcher
                        .on_deadline(&subtitles, now)
                        .map(|(result, _)| result.outcome),
                );
                for outcome in outcomes {
                    if let MatchOutcome::Match { id, .. } = outcome {
                        matched.push(id.as_str().to_owned());
                    }
                }
            }
            // WholeText is stateless; the session drops its repeat by entry id.
            matched.dedup();
            assert_eq!(matched, [line], "{mode:?} {readings:?}");
        }
    }
}

#[test]
fn a_garbled_page_does_not_restart_or_replace_the_line_being_read() {
    let subtitles = pack(&[
        "Nikt nie wie, co się stanie jutro rano, ale oni będą.",
        "Będą...",
    ]);
    let mut matcher = build_matcher(MatchingMode::StartsWith, THRESHOLD);
    let now = Instant::now();
    let mut read = |text: &str, now| {
        let detected = DetectedSubtitle::new(text.to_owned(), 1.0);
        matcher.on_text(&subtitles, &detected, now).outcome
    };
    let first = read("Nikt nie wie, co się stanie jutro rano,", now);
    assert!(matches!(first, MatchOutcome::Match { .. }), "{first:?}");
    let page = read("ale oni beda", now + Duration::from_secs(2));
    assert!(
        matches!(page, MatchOutcome::Continuation { .. }),
        "{page:?}"
    );
}

#[test]
fn separate_speakers_with_garbled_replies_are_both_found() {
    let subtitles = pack(&["Gdzie oni są?", "Będą...", "Był tu."]);
    for hits in [
        segment_lines(&subtitles, &["Gdzie oni sa?", "Beda", "Byt tu"], THRESHOLD),
        segment_lines_starts_with(&subtitles, &["Gdzie oni sa?", "Beda", "Byt tu"], THRESHOLD),
    ] {
        let ids: Vec<&str> = hits.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(ids, ["Gdzie oni są?", "Będą...", "Był tu."]);
    }
}

#[test]
fn helpers_that_follow_a_match_accept_the_same_reading() {
    assert_eq!(
        subtitle_fragment_range("Beda", "Będą...", THRESHOLD),
        Some(0..4)
    );
    assert_eq!(subtitle_fragment_range("Dom", "Tom.", THRESHOLD), None);
    let subtitles = pack(&["Będą..."]);
    assert_eq!(
        resolve_speaker_strip("Beda", "Anna: Beda", &subtitles, THRESHOLD),
        "Beda"
    );
}
