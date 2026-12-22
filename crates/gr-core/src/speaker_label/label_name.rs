/// Longest speaker name accepted, in characters.
pub(crate) const MAX_LABEL_NAME_CHARS: usize = 40;

/// Whether `s` is shaped like a character name.
///
/// Same rules as the legacy `Name:` predicate (letters of any script, digits,
/// spaces, `-`, `.`, no `..`), plus apostrophes for `O'Brien`, and at least one
/// letter so a lone digit is not a name. Deliberately no word-count cap:
/// `Lady Maria of the Astral Clocktower` is a real label.
pub(crate) fn is_label_name(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > MAX_LABEL_NAME_CHARS || s.contains("..") {
        return false;
    }
    s.chars().any(char::is_alphabetic)
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '\'' | '’'))
}

/// Whether every letter in `s` is uppercase (and there is at least one).
pub(crate) fn is_all_caps(s: &str) -> bool {
    let mut letters = s.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek().is_some() && letters.all(char::is_uppercase)
}

#[cfg(test)]
mod tests {
    use super::{is_all_caps, is_label_name};

    #[test]
    fn accepts_real_names() {
        for name in [
            "Gorman",
            "Złodziej",
            "O'Brien",
            "Mr. Foo-Bar",
            "EDWARD KENWAY",
            "Ai",
        ] {
            assert!(is_label_name(name), "{name}");
        }
    }

    #[test]
    fn rejects_non_names() {
        for text in ["", "1", "Hej, ty", "Nie... nie", "co?", &"a".repeat(41)] {
            assert!(!is_label_name(text), "{text}");
        }
    }

    #[test]
    fn detects_caps() {
        assert!(is_all_caps("STEDE BONNET"));
        assert!(!is_all_caps("Stede Bonnet"));
        assert!(!is_all_caps("123"));
    }
}
