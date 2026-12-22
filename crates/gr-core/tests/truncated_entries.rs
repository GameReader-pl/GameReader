//! Pack texts cut off in the middle of a word still belong to the whole
//! caption. Some packs were exported with a length limit: the clip says the
//! complete line, but the stored text stops after 125 characters.

use std::time::{Duration, Instant};

use gr_core::{
    build_matcher, DetectedSubtitle, MatchOutcome, MatchingMode, SubtitleEntry, SubtitleId,
    SubtitlesFile,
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
