//! Pack texts cut off in the middle of a word still belong to the whole
//! caption. Some packs were exported with a length limit: the clip says the
//! complete line, but the stored text stops after 125 characters.

use std::time::{Duration, Instant};

use gr_core::{
    build_matcher, segment_lines, subtitle_fragment_range, DetectedSubtitle, MatchOutcome,
    MatchingMode, SubtitleEntry, SubtitleId, SubtitlesFile,
};

const THRESHOLD: f64 = 0.85;

const GRATEFUL: &str = "Świetnie. Don Salieri kazał ci powiedzieć, że jest bardzo wdzięczny, \
     więc jak będziesz kiedyś czegoś potrzebował, pożyczki al";
const GRATEFUL_ON_SCREEN: &str = "Świetnie. Don Salieri kazał ci powiedzieć, że jest bardzo \
     wdzięczny, więc jak będziesz kiedyś czegoś potrzebował, pożyczki albo uczciwej pracy, to \
     przyjdź i spytaj. Don pamięta o przyjaciołach.";
const ONE_MORE: &str = "Jeszcze jedno. Sprawa zostaje między nami. Jak ktokolwiek spyta, skąd \
     masz forsę, to wygrałeś ją w pokera. A zadrapania na au";
const ONE_MORE_ON_SCREEN: &str = "Jeszcze jedno. Sprawa zostaje między nami. Jak ktokolwiek \
     spyta, skąd masz forsę, to wygrałeś ją w pokera. A zadrapania na aucie? Skręciłeś \
     gwałtownie, żeby nie wjechać w staruszkę. Rozumiemy się?";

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

/// The Mafia lines next to the short entries that used to win over them.
fn mafia() -> Vec<&'static str> {
    vec![
        "Świetnie.",
        "Świetnie. A forsę masz?",
        "Jeszcze jedną!",
        "Don Salieri kazał Pauliemu oprowadzić cię po jego barze.",
        GRATEFUL,
        ONE_MORE,
    ]
}

fn opened<'a>(pack: &'a SubtitlesFile, reading: &str) -> Option<&'a str> {
    pack.find_starts_with_best(reading, THRESHOLD)
        .map(|(_, entry)| entry.text.as_str())
}

#[test]
fn a_cut_entry_beats_a_short_one_sharing_its_opening() {
    // Over 255 distinct characters select the wide index.
    let filler: String = ('一'..).take(300).collect();
    let mut wide = mafia();
    wide.push(&filler);
    for pack in [pack(&mafia()), pack(&wide)] {
        for (reading, line) in [
            (GRATEFUL_ON_SCREEN, GRATEFUL),
            (ONE_MORE_ON_SCREEN, ONE_MORE),
        ] {
            assert_eq!(opened(&pack, reading), Some(line));
        }
        // Read with a lost space, as in the reported session.
        let garbled = GRATEFUL_ON_SCREEN.replace("ci powiedzieć", "cipowiedzieć");
        assert_eq!(opened(&pack, &garbled), Some(GRATEFUL));
    }
}

#[test]
fn rereading_the_caption_does_not_restart_the_cut_entry() {
    let subtitles = pack(&mafia());
    let mut matcher = build_matcher(MatchingMode::StartsWith, THRESHOLD);
    let mut now = Instant::now();
    let garbled = GRATEFUL_ON_SCREEN.replace("ci powiedzieć", "cipowiedzieć");
    let mut matched = Vec::new();
    for reading in [GRATEFUL_ON_SCREEN, &garbled, GRATEFUL_ON_SCREEN] {
        let detected = DetectedSubtitle::new(reading.to_owned(), 1.0);
        if let MatchOutcome::Match { text, .. } =
            matcher.on_text(&subtitles, &detected, now).outcome
        {
            matched.push(text);
        }
        now += Duration::from_secs(1);
    }
    assert_eq!(matched, [GRATEFUL]);
}

#[test]
fn a_complete_short_reply_keeps_its_own_entry() {
    let pack = pack(&mafia());
    for line in ["Świetnie.", "Jeszcze jedną!", "Świetnie. A forsę masz?"] {
        assert_eq!(opened(&pack, line), Some(line));
    }
}

#[test]
fn the_complete_entry_beats_the_cut_one() {
    let pack = pack(&[GRATEFUL, GRATEFUL_ON_SCREEN]);
    assert_eq!(opened(&pack, GRATEFUL_ON_SCREEN), Some(GRATEFUL_ON_SCREEN));
}

#[test]
fn a_cut_word_needs_a_long_agreement_and_every_other_word() {
    // Too short: "pewn" may as well be another word.
    assert_eq!(
        opened(&pack(&["To pewn"]), "To pewnie maszt radiowy."),
        None
    );
    // Long enough, but a different sentence before the cut.
    let other = ONE_MORE.replace("wygrałeś", "przegrałeś");
    assert_eq!(opened(&pack(&[&other]), ONE_MORE_ON_SCREEN), None);
}

/// Captions read in Grand Theft Auto VI sessions, and their pack texts a few
/// letters short.
const CUT_ENDINGS: [(&str, &str); 7] = [
    (
        "Ale zrobię to. Kiedy będziemy mieć forsę, ustatkujemy się. Ona jest dla ciebie ważna, prawda?",
        "Ale zrobię to. Kiedy będziemy mieć forsę, ustatkujemy się. Ona jest dla ciebie ważna, praw",
    ),
    (
        "Nie chciała, żeby jej córka była z gołodupcem. Rozumiem ją. Ale teraz nieźle zarabiamy.",
        "Nie chciała, żeby jej córka była z gołodupcem. Rozumiem ją. Ale teraz nieźle zarabia",
    ),
    (
        "Kiedy zerwaliśmy.. Strasznie na ciebie najeżdżałam, Jay.",
        "Kiedy zerwaliśmy... Strasznie na ciebie najeżdżałam, J",
    ),
    (
        "Ręce precz od moich frytek. Są moje. Kup sobie swoje.",
        "Ręce precz od moich frytek. Są moje. Kup sobie swo",
    ),
    (
        "Hej, odpalicie parę drobniaków albo coś do jedzenia?",
        "Hej, odpalicie parę drobniaków albo coś do jedzen",
    ),
    // Shorter texts lose one letter, which passes as a misreading.
    (
        "Postanowiłem przekonać ją do siebie.",
        "Postanowiłem przekonać ją do siebi",
    ),
    (
        "Dlaczego? Chodzi o to, że jestem białasem?",
        "Dlaczego? Chodzi o to, że jestem białase",
    ),
];

fn whole<'a>(pack: &'a SubtitlesFile, reading: &str) -> Option<&'a str> {
    pack.find_by_text_fuzzy(reading, THRESHOLD)
        .map(|entry| entry.text.as_str())
}

#[test]
fn whole_text_finds_an_entry_cut_in_its_last_word() {
    let filler: String = ('一'..).take(300).collect();
    let lines = CUT_ENDINGS.map(|(_, line)| line);
    let mut wide = lines.to_vec();
    wide.push(&filler);
    for pack in [pack(&lines), pack(&wide)] {
        for (reading, line) in CUT_ENDINGS {
            assert_eq!(whole(&pack, reading), Some(line));
            // The recognizer lost the diacritics as well.
            let garbled = reading.replace('ę', "e").replace('ż', "z");
            assert_eq!(whole(&pack, &garbled), Some(line), "{garbled}");
        }
    }
}

#[test]
fn every_matching_mode_plays_a_cut_entry_once() {
    let captions = [&CUT_ENDINGS[..], &CUT_NUMBERS[..]].concat();
    let lines: Vec<&str> = captions.iter().map(|&(_, line)| line).collect();
    let subtitles = pack(&lines);
    for mode in [
        MatchingMode::WholeText,
        MatchingMode::StartsWith,
        MatchingMode::Typewriter {
            capture_interval: Duration::from_millis(250),
        },
    ] {
        for &(reading, line) in &captions {
            let mut matcher = build_matcher(mode, THRESHOLD);
            let mut now = Instant::now();
            let mut matched = Vec::new();
            for _ in 0..2 {
                let detected = DetectedSubtitle::new(reading.to_owned(), 1.0);
                let mut outcomes = vec![matcher.on_text(&subtitles, &detected, now).outcome];
                now += Duration::from_secs(1);
                outcomes.extend(
                    matcher
                        .on_deadline(&subtitles, now)
                        .map(|(result, _)| result.outcome),
                );
                for outcome in outcomes {
                    if let MatchOutcome::Match { text, .. } = outcome {
                        matched.push(text);
                    }
                }
            }
            // WholeText is stateless; the session drops its repeat by entry id.
            matched.dedup();
            assert_eq!(matched, [line], "{mode:?}");
        }
    }
}

#[test]
fn a_cut_entry_and_the_reply_below_it_are_both_found() {
    let (reading, line) = CUT_ENDINGS[0];
    let pack = pack(&[line, "No nie wiem."]);
    let hits = segment_lines(&pack, &[reading, "No nie wiem."], THRESHOLD);
    let ids: Vec<&str> = hits.iter().map(|hit| hit.id.as_str()).collect();
    assert_eq!(ids, [line, "No nie wiem."]);
}

#[test]
fn following_a_match_accepts_the_cut_entry() {
    let (reading, line) = CUT_ENDINGS[0];
    assert!(subtitle_fragment_range(reading, line, THRESHOLD).is_some());
}

#[test]
fn whole_text_prefers_the_complete_entry_to_the_cut_one() {
    let (reading, line) = CUT_ENDINGS[0];
    let garbled = reading.replace("forsę", "forse");
    assert_eq!(whole(&pack(&[line, reading]), &garbled), Some(reading));
}

#[test]
fn whole_text_rejects_another_sentence_with_a_cut_ending() {
    let (reading, line) = CUT_ENDINGS[0];
    for other in [
        // Another word before the cut.
        line.replace("ciebie", "niego"),
        // Another last word.
        line.replace("praw", "koch"),
        // What is left of another last word is a single letter.
        line.replace("praw", "w"),
        // A number is not what is left of a word.
        line.replace("praw", "1"),
    ] {
        assert_eq!(whole(&pack(&[&other]), reading), None, "{other}");
    }
}

/// Captions whose last number the export cut.
const CUT_NUMBERS: [(&str, &str); 5] = [
    (
        "Przebrała się miarka. Dzwonię na 911.",
        "Przebrała się miarka. Dzwonię na 91",
    ),
    (
        "911! Niech ktoś zadzwoni na 911!",
        "911! Niech ktoś zadzwoni na 91",
    ),
    (
        "10-91, potwierdzam! Potwierdzam 10-91.",
        "10-91, potwierdzam! Potwierdzam 10-9",
    ),
    (
        "Nie powinien przyjmować gości. Pokój 207.",
        "Nie powinien przyjmować gości. Pokój 20",
    ),
    (
        "Mój telefon ma tylko jeden numer, szmato. Jebane 911.",
        "Mój telefon ma tylko jeden numer, szmato. Jebane 9",
    ),
];

#[test]
fn an_entry_cut_in_its_last_number_is_found() {
    let pack = pack(&CUT_NUMBERS.map(|(_, line)| line));
    for (reading, line) in CUT_NUMBERS {
        assert_eq!(whole(&pack, reading), Some(line));
        assert_eq!(opened(&pack, reading), Some(line));
    }
}

#[test]
fn the_complete_number_beats_the_cut_one() {
    let (reading, line) = CUT_NUMBERS[3];
    let garbled = reading.replace("gości", "gosci");
    let pack = pack(&[line, reading]);
    for text in [reading, &garbled] {
        assert_eq!(whole(&pack, text), Some(reading));
        assert_eq!(opened(&pack, text), Some(reading));
    }
}

#[test]
fn another_number_is_still_another_line() {
    for (reading, line) in [
        // The digits that are there differ.
        (
            "Nie powinien przyjmować gości. Pokój 317.",
            "Nie powinien przyjmować gości. Pokój 20",
        ),
        // Not the last word, so nothing was cut.
        (
            "Masz jeszcze 15 minut, żeby stąd wyjść.",
            "Masz jeszcze 1 minut, żeby stąd wyjść.",
        ),
        // Too short to have been cut.
        ("Mam 15.", "Mam 1"),
    ] {
        assert_eq!(whole(&pack(&[line]), reading), None, "{reading}");
        assert_eq!(opened(&pack(&[line]), reading), None, "{reading}");
    }
}

#[test]
fn whole_text_does_not_complete_a_short_entry() {
    assert_eq!(whole(&pack(&["Nie chcę praw"]), "Nie chcę prawdy."), None);
}

#[test]
fn whole_text_finds_every_caption_the_export_cut() {
    // The export took two characters off captions under 50 and three off longer
    // ones, wherever that landed in the last word.
    let words = "Kiedy będziemy mieć forsę, ustatkujemy się razem gdzieś daleko stąd, \
         bo tutaj nikt nam już nigdy nie pozwoli spokojnie żyć";
    let endings = [
        "i",
        "ty",
        "Jay",
        "nie",
        "co",
        "forsa",
        "prawda",
        "zarabiamy",
    ];
    let starts: Vec<usize> = words.match_indices(' ').map(|(at, _)| at).collect();
    for start in starts {
        for ending in endings {
            for mark in [".", "?", "!"] {
                let caption = format!("{} {ending}{mark}", &words[..start]);
                let length = caption.chars().count();
                if length < 30 {
                    continue;
                }
                let lost = if length < 50 { 2 } else { 3 };
                let cut: String = caption.chars().take(length - lost).collect();
                assert_eq!(whole(&pack(&[&cut]), &caption), Some(cut.as_str()));
            }
        }
    }
}
