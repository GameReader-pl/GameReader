//! Captions from Mafia: Definitive Edition whose pack texts stop mid-word after
//! 125 characters. The session used to speak a short entry with the same opening.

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
