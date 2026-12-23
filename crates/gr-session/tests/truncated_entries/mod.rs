//! Captions from Mafia: Definitive Edition whose pack texts stop mid-word after
//! 125 characters. The session used to speak a short entry with the same opening.
//! Grand Theft Auto VI texts lose a few last letters; WholeText skipped them.

use super::*;

const GRATEFUL: &str = "Świetnie. Don Salieri kazał ci powiedzieć, że jest bardzo wdzięczny, więc jak będziesz kiedyś czegoś potrzebował, pożyczki albo uczciwej pracy, to przyjdź i spytaj. Don pamięta o przyjaciołach.";
const ONE_MORE: &str = "Jeszcze jedno. Sprawa zostaje między nami. Jak ktokolwiek spyta, skąd masz forsę, to wygrałeś ją w pokera. A zadrapania na aucie? Skręciłeś gwałtownie, żeby nie wjechać w staruszkę. Rozumiemy się?";

fn cut(text: &str) -> String {
    text.chars().take(125).collect()
}

#[tokio::test]
async fn whole_captions_play_their_cut_entries_once() {
    let garbled = GRATEFUL.replace("ci powiedzieć", "cipowiedzieć");
    let played = play_all(
        vec![
            entry("output1 (1742)", "Świetnie."),
            entry("output1 (2152)", "Jeszcze jedną!"),
            entry("output1 (8211)", &cut(GRATEFUL)),
            entry("output1 (8221)", &cut(ONE_MORE)),
        ],
        vec![
            detected(GRATEFUL),
            detected(&garbled),
            detected(GRATEFUL),
            detected(ONE_MORE),
            detected(ONE_MORE),
        ],
        MatchingMode::StartsWith,
    )
    .await;
    assert_eq!(played, ["output1 (8211)", "output1 (8221)"]);
}

/// The captions of Grand Theft Auto VI session a09d4cf3 in reading order, with
/// the pack texts of the clips. Three of the nine used to stay silent.
const SESSION: [(&str, &str); 9] = [
    ("Postanowiłem przekonać ją do siebie.", "Postanowiłem przekonać ją do siebi"),
    ("Naprawdę nie musisz.", "Naprawdę nie musisz."),
    (
        "Ale zrobię to. Kiedy będziemy mieć forsę, ustatkujemy się. Ona jest dla ciebie ważna, prawda?",
        "Ale zrobię to. Kiedy będziemy mieć forsę, ustatkujemy się. Ona jest dla ciebie ważna, praw",
    ),
    (
        "Nie chciała, żeby jej córka była z gołodupcem. Rozumiem ją. Ale teraz nieźle zarabiamy.",
        "Nie chciała, żeby jej córka była z gołodupcem. Rozumiem ją. Ale teraz nieźle zarabia",
    ),
    ("No nie wiem.", "No nie wiem."),
    ("Dlaczego? Chodzi o to, że jestem białasem?", "Dlaczego? Chodzi o to, że jestem białase"),
    ("Nie, nie o to.", "Nie, nie o to."),
    ("To o co?", "To o co?"),
    (JAY, "Kiedy zerwaliśmy... Strasznie na ciebie najeżdżałam, J"),
];
const JAY: &str = "Kiedy zerwaliśmy... Strasznie na ciebie najeżdżałam, Jay.";

fn session_pack() -> Vec<SubtitleEntry> {
    SESSION.iter().map(|(_, text)| entry(text, text)).collect()
}

/// A reading of the line on screen that `lifetime` stands for.
fn reading_of(lifetime: &Arc<()>, text: &str) -> DetectedSubtitle {
    DetectedSubtitle {
        line_lifetimes: vec![Arc::clone(lifetime)],
        ..detected_lines(&[text])
    }
}

#[tokio::test]
async fn the_logged_session_plays_every_caption_once() {
    let mut readings: Vec<DetectedSubtitle> = SESSION[..8]
        .iter()
        .map(|(caption, _)| reading_of(&Arc::new(()), caption))
        .collect();
    // The last caption was read twice while it stayed on screen.
    let last = Arc::new(());
    readings.push(reading_of(&last, &JAY.replace("...", "..")));
    readings.push(reading_of(&last, JAY));

    let played = play_all(session_pack(), readings, MatchingMode::WholeText).await;
    assert_eq!(played, SESSION.map(|(_, text)| text));
}

#[tokio::test]
async fn a_cut_entry_plays_again_only_when_replays_are_allowed() {
    for (suppress, plays) in [(false, 2), (true, 1)] {
        let readings = vec![
            reading_of(&Arc::new(()), JAY),
            reading_of(&Arc::new(()), JAY),
        ];
        let played =
            play_all_with_suppression(session_pack(), readings, MatchingMode::WholeText, suppress)
                .await;
        assert_eq!(played.len(), plays, "suppression {suppress}: {played:?}");
    }
}
