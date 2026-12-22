//! ASS event → plain text, as the player's own converter (`sub_5AAA90`) does it.

const DIALOGUE: &str = "Dialogue:";
const FIELDS_BEFORE_TEXT: usize = 9;

/// Plain text of every `Dialogue:` row joined by `\n`; `None` when there is none or a
/// row has fewer than nine fields before its text.
///
/// Matches the engine byte for byte: override blocks (`{...}`, nesting counted) are
/// removed, `\N`/`\n` become newlines, `\h` a space, any other escape is dropped, and
/// trailing CR/LF is trimmed. Visible spaces and repeated rows are kept.
pub(super) fn to_plain(raw: &str) -> Option<String> {
    let mut lines = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find(DIALOGUE) {
        let mut text = &rest[start..];
        for _ in 0..FIELDS_BEFORE_TEXT {
            text = &text[text.find(',')? + 1..];
        }
        let end = text.find('\n').unwrap_or(text.len());
        lines.push(strip_row(&text[..end]));
        rest = &text[end..];
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn strip_row(row: &str) -> String {
    let mut line = String::new();
    let mut depth = 0i32;
    let mut escaped = false;
    for c in row.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if depth != 0 => {}
            _ if escaped => {
                match c {
                    'n' | 'N' => line.push('\n'),
                    'h' => line.push(' '),
                    _ => {}
                }
                escaped = false;
            }
            '\\' => escaped = true,
            _ => line.push(c),
        }
    }
    line.trim_end_matches(['\r', '\n']).to_owned()
}
