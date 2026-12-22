use super::label_name::{is_all_caps, is_label_name};

/// Longest name line accepted, in characters.
const MAX_NAME_LINE_CHARS: usize = 30;
/// Words allowed in a name line with nothing else suggesting it is a label.
const PLAIN_MAX_WORDS: usize = 3;
/// Words allowed once the layout or casing marks the line as a label.
const MARKED_MAX_WORDS: usize = 6;

/// Whether `line` — the top line of a subtitle with `next` below it — looks
/// like a speaker name printed on its own line (`EDWARD KENWAY`, `Diana`).
///
/// `layout_evidence` is the caller's geometric reading of the two boxes: a
/// different text height or a wider gap than between dialogue lines. It, or an
/// all-caps name over mixed-case dialogue, lets a longer name through; without
/// either, only short names qualify, because the top line of wrapped dialogue
/// with no punctuation looks the same.
///
/// This only proposes the strip. The session still compares the pack's match
/// with and without the line and keeps the better one.
#[must_use]
pub fn is_name_line(line: &str, next: &str, layout_evidence: bool) -> bool {
    let line = line.trim();
    if next.trim().is_empty()
        || line.chars().count() > MAX_NAME_LINE_CHARS
        || line.ends_with('.')
        || !is_label_name(line)
    {
        return false;
    }
    let marked = layout_evidence || (is_all_caps(line) && !is_all_caps(next));
    let max_words = if marked {
        MARKED_MAX_WORDS
    } else {
        PLAIN_MAX_WORDS
    };
    line.split_whitespace().count() <= max_words
}

#[cfg(test)]
mod tests {
    use super::is_name_line;

    #[test]
    fn recognises_name_lines_from_real_games() {
        let cases = [
            ("EDWARD KENWAY", "Oczywiście, że tak. Złodziejaszek"),
            ("STEDE BONNET", "możemy chyba uznać ten dzień"),
            ("DUNCAN WALPOLE", "Przeklęty, francowaty piracie!"),
            ("Diana", "He, he, he... Ale super się tak rozmawia!"),
            ("Nicholas", "Oho? No to może następnym razem"),
            ("Ken", "Tu statek badawczy Eurotas. IDUS, słyszysz mnie?"),
            ("Ai", "Our boss gives us impossible tasks and most of us"),
            ("Jung", "Here's a good spot to sit."),
        ];
        for (line, next) in cases {
            assert!(is_name_line(line, next, false), "{line}");
        }
    }

    #[test]
    fn rejects_dialogue_lines() {
        let cases = [
            ("Oczywiście, że tak. Złodziejaszek", "nie stawiał oporu."),
            ("możemy chyba uznać ten dzień", "za dość fortunny, prawda?"),
            (
                "Tu statek badawczy Eurotas. IDUS, słyszysz mnie?",
                "Odbiór. No dalej...",
            ),
            ("Tak.", "Idziemy."),
            ("Diana", ""),
        ];
        for (line, next) in cases {
            assert!(!is_name_line(line, next, false), "{line}");
        }
    }

    #[test]
    fn layout_evidence_admits_longer_names() {
        let name = "Lady Maria of the Clocktower";
        assert!(!is_name_line(name, "Witaj, łowco.", false));
        assert!(is_name_line(name, "Witaj, łowco.", true));
    }
}
