use std::fmt;

const MAX_NAME_LEN: usize = 40;

/// Removes a leading `Name:` / `Name;` / `Name|` / `Name!` prefix when the
/// candidate "name" part matches a simple name-shape predicate:
/// ≤ 40 chars, only letters/digits/spaces/hyphens/dots, no consecutive dots,
/// no newline.
///
/// Returns the trimmed body (no leading whitespace) on success. The original
/// input is returned via `None` when the candidate is not name-shape — the
/// caller should keep the raw text in that case.
///
/// Derived from vuxify's `vuxify-subtitles-ocr::strip_speaker_prefix`, with the
/// consecutive-dot rule added — see `is_name_shape` for why the original
/// predicate was not safe on real dialogue.
pub fn strip_speaker_prefix(text: &str) -> Option<&str> {
    let (name, body) = split_on_separator(text)?;
    if !is_name_shape(name) {
        return None;
    }
    Some(body)
}

fn split_on_separator(text: &str) -> Option<(&str, &str)> {
    for sep in [':', ';', '|', '!'] {
        if let Some(idx) = text.find(sep) {
            let name = &text[..idx];
            let body = &text[idx + sep.len_utf8()..].trim_start();
            if !name.is_empty() && !body.is_empty() {
                return Some((name, body));
            }
        }
    }
    None
}

/// Whether `s` looks like a speaker label rather than the start of a sentence.
///
/// The charset alone is not enough. `!` is accepted as a separator because OCR
/// misreads `:` as `!`, which means *any* exclamation inside the first
/// [`MAX_NAME_LEN`] bytes offers itself as a split point — and since `.` is
/// allowed (for `Mr. Foo-Bar`), an ellipsis spelled as three ASCII dots reads
/// as name-shape too. Real dialogue then loses its opening clause:
/// `"Ale ja nie... Ja nie! Ani trochę!..."` had `"Ale ja nie... Ja nie"`
/// accepted as a speaker name. Because the strip runs per detected line, it is
/// the *first* line of a wrapped subtitle that gets eaten, and the mangled text
/// then misses the pack entirely.
///
/// Rejecting consecutive dots closes that off. Note a single `…` (U+2026) was
/// never affected — it fails the charset test — so this only ever misfired on
/// frames where OCR spelled the ellipsis as three ASCII dots, which is why it
/// looked intermittent.
///
/// Deliberately **not** capped by word count: speaker labels are not reliably
/// short (`Dutch van der Linde`, `Lady Maria of the Astral Clocktower`), so any
/// cap loose enough to keep those is too loose to reject a sentence. The
/// residual risk is a short exclamation (`"Uwaga! ..."`) still reading as a
/// name; bounding that would mean dropping `!` as a separator entirely, which
/// costs the OCR-misread tolerance it exists for.
fn is_name_shape(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_NAME_LEN {
        return false;
    }
    if s.contains("..") {
        return false;
    }
    s.chars()
        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '.')
}

/// Error returned when [`strip_speaker_prefix`] cannot find a name-shaped
/// prefix. Unused at the moment (the function returns `Option<&str>`
/// directly) but kept for symmetry with future error paths.
#[derive(Debug)]
#[allow(dead_code)]
pub struct StripError;

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("strip_speaker_prefix: no name-shaped prefix found")
    }
}

impl std::error::Error for StripError {}

#[cfg(test)]
mod tests {
    use super::strip_speaker_prefix;

    #[test]
    fn strips_canonical_name_colon() {
        assert_eq!(
            strip_speaker_prefix("Eredin: Watch yourself"),
            Some("Watch yourself")
        );
    }

    #[test]
    fn strips_misread_separator_semicolon() {
        assert_eq!(
            strip_speaker_prefix("Eredin; Watch yourself"),
            Some("Watch yourself")
        );
    }

    #[test]
    fn strips_pipe_separator() {
        assert_eq!(strip_speaker_prefix("Geralt| Hmm."), Some("Hmm."));
    }

    #[test]
    fn strips_exclamation_separator() {
        assert_eq!(
            strip_speaker_prefix("Yennefer! Come here."),
            Some("Come here.")
        );
    }

    #[test]
    fn trims_leading_whitespace_in_body() {
        assert_eq!(
            strip_speaker_prefix("Eredin: Watch yourself"),
            Some("Watch yourself")
        );
    }

    #[test]
    fn accepts_hyphens_and_dots_in_name() {
        assert_eq!(strip_speaker_prefix("Mr. Foo-Bar: hello"), Some("hello"),);
    }

    #[test]
    fn rejects_oversized_name() {
        let long = "a".repeat(41);
        let text = format!("{long}: body");
        assert_eq!(strip_speaker_prefix(&text), None);
    }

    #[test]
    fn rejects_name_with_newline() {
        assert_eq!(strip_speaker_prefix("First\nLast: body"), None);
    }

    /// Regression: a real RDR2 line lost its opening clause because
    /// `"Ale ja nie... Ja nie"` passed the old name-shape predicate — the
    /// stripped text then missed the pack and no audio played.
    #[test]
    fn keeps_dialogue_whose_opening_clause_ends_in_an_exclamation() {
        let line = "Ale ja nie... Ja nie! Ani troche! Tu... w tej starej głowie już nic nie ma!";
        assert_eq!(strip_speaker_prefix(line), None);
    }

    #[test]
    fn rejects_a_name_candidate_containing_an_ellipsis() {
        // Spelled as three ASCII dots — a single `…` was already rejected by
        // the charset rule, which is why this only ever bit on some frames.
        assert_eq!(strip_speaker_prefix("Nie... nie! Chodz tu."), None);
        // A single dot is still a legitimate name character.
        assert_eq!(strip_speaker_prefix("Mr. Foo: hello"), Some("hello"));
    }

    /// Speaker labels are not reliably short, so nothing here may key off word
    /// count — these are real character names from shipped games.
    #[test]
    fn keeps_stripping_multi_word_character_names() {
        for name in [
            "Dutch van der Linde",
            "Lady Maria of the Astral Clocktower",
            "Kapitan Jan Kowalski",
            "Mr. Foo-Bar",
            "Geralt",
        ] {
            let line = format!("{name}: body");
            assert_eq!(
                strip_speaker_prefix(&line),
                Some("body"),
                "should still strip {name:?}"
            );
        }
    }

    #[test]
    fn rejects_when_separator_missing() {
        assert_eq!(strip_speaker_prefix("plain subtitle"), None);
    }

    #[test]
    fn rejects_when_body_is_empty() {
        assert_eq!(strip_speaker_prefix("Name:"), None);
    }

    #[test]
    fn rejects_when_name_is_empty() {
        assert_eq!(strip_speaker_prefix(": body"), None);
    }
}
