use super::label_name::{is_label_name, MAX_LABEL_NAME_CHARS};

/// Real opening brackets.
pub(crate) const OPEN_BRACKETS: [char; 7] = ['[', '(', '{', '<', '【', '「', '『'];
/// Real closing brackets.
pub(crate) const CLOSE_BRACKETS: [char; 7] = [']', ')', '}', '>', '】', '」', '』'];
/// Glyphs OCR produces for a thin opening bracket.
const OPEN_LOOKALIKES: [char; 4] = ['|', 'l', 'I', '1'];
/// Glyphs OCR produces for a thin closing bracket.
const CLOSE_LOOKALIKES: [char; 5] = ['|', 'l', 'I', '1', 'J'];

/// Removes a leading `[Name]` label (also `(Name)`, `<Name>`, `【Name】`,
/// `「Name」`) and returns the dialogue after it.
///
/// Tolerates how OCR reads thin brackets: `|Gorman]`, `[Gorman1 …` and a
/// missing opening bracket (`Gorman] …`) all strip. At least one side must be
/// a real bracket, so a sentence that merely starts with `l` or `I` is never a
/// label. Returns `None` when there is no label-shaped prefix or nothing
/// follows it.
#[must_use]
pub fn strip_bracket_prefix(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let first = text.chars().next()?;
    let real_open = OPEN_BRACKETS.contains(&first);
    let name_start = if real_open || OPEN_LOOKALIKES.contains(&first) {
        first.len_utf8()
    } else {
        0
    };
    let rest = &text[name_start..];

    // A real closing bracket wins: names contain `l`/`I`, so a lookalike scan
    // would cut `[Walpole]` at `Wal`.
    let window = || rest.char_indices().take(MAX_LABEL_NAME_CHARS + 1);
    if let Some((idx, close)) = window().find(|(_, c)| CLOSE_BRACKETS.contains(c)) {
        return label_and_body(rest, idx, close);
    }
    if !real_open {
        return None;
    }
    // A lookalike only closes a label when it ends a word: `[Gorman1 Długo`.
    window()
        .filter(|&(idx, c)| {
            CLOSE_LOOKALIKES.contains(&c)
                && rest[idx + c.len_utf8()..].starts_with(char::is_whitespace)
        })
        .find_map(|(idx, close)| label_and_body(rest, idx, close))
}

fn label_and_body(rest: &str, close_idx: usize, close: char) -> Option<&str> {
    let name = &rest[..close_idx];
    let body = rest[close_idx + close.len_utf8()..].trim_start();
    (is_label_name(name) && !body.is_empty()).then_some(body)
}

#[cfg(test)]
mod tests {
    use super::strip_bracket_prefix;

    #[test]
    fn strips_bracket_labels_from_real_games() {
        let cases = [
            (
                "[Gorman] Długo zastanawiałem się, jak najlepiej wesprzeć moich braci.",
                "Długo zastanawiałem się, jak najlepiej wesprzeć moich braci.",
            ),
            (
                "[Oonagh] O taaa...? Ten, który ciągle zapominał o przewijaniu kaset?",
                "O taaa...? Ten, który ciągle zapominał o przewijaniu kaset?",
            ),
            (
                "[Antwan] Gówniany zacinacz, jeśli chcesz znać moje zdanie,",
                "Gówniany zacinacz, jeśli chcesz znać moje zdanie,",
            ),
            (
                "[Conway] Bierzesz się za mistrza szpiegowskiego Sola, tak?",
                "Bierzesz się za mistrza szpiegowskiego Sola, tak?",
            ),
            ("(Lady Maria) Witaj.", "Witaj."),
            ("【Ai】こんにちは", "こんにちは"),
        ];
        for (input, body) in cases {
            assert_eq!(strip_bracket_prefix(input), Some(body), "{input}");
        }
    }

    #[test]
    fn tolerates_ocr_bracket_misreads() {
        assert_eq!(strip_bracket_prefix("|Gorman] Długo"), Some("Długo"));
        assert_eq!(strip_bracket_prefix("[Gorman1 Długo"), Some("Długo"));
        assert_eq!(strip_bracket_prefix("[GormanJ Długo"), Some("Długo"));
        assert_eq!(strip_bracket_prefix("Gorman] Długo"), Some("Długo"));
        assert_eq!(strip_bracket_prefix("(Gorman] Długo"), Some("Długo"));
    }

    #[test]
    fn names_containing_lookalike_letters_are_kept_whole() {
        assert_eq!(strip_bracket_prefix("[Walpole] Hej"), Some("Hej"));
        assert_eq!(strip_bracket_prefix("[Isla Lowell] Hej"), Some("Hej"));
    }

    #[test]
    fn leaves_ordinary_dialogue_alone() {
        for text in [
            "Ile to kosztuje?",
            "lubię placki",
            "I tak nie pójdę.",
            "Oczywiście, że tak.",
            "[Gorman]",
            "[] tekst",
            "[To jest bardzo długi nawias, który nie jest imieniem postaci w ogóle] x",
        ] {
            assert_eq!(strip_bracket_prefix(text), None, "{text}");
        }
    }
}
