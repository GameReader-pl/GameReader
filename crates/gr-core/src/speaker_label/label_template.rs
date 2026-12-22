use std::fmt;

use super::bracket_prefix::{CLOSE_BRACKETS, OPEN_BRACKETS};
use super::label_name::{is_label_name, MAX_LABEL_NAME_CHARS};

/// Placeholder that marks where the speaker's name sits in a custom pattern.
/// Matched ASCII case-insensitively, so `{NAME}` works too.
pub const NAME_PLACEHOLDER: &str = "{name}";

/// A pack author's custom label pattern, such as `[{name}]`, `{name} >` or
/// `** {name} **`: literal text around one name placeholder.
///
/// Templates, not regular expressions: they are what an author can write
/// without help, they cannot backtrack, and their literals can be matched with
/// the bracket tolerance OCR needs (`[` read as `(`). Whitespace in a literal
/// matches any run of whitespace, including none; letters compare
/// case-insensitively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelTemplate<'a> {
    prefix: &'a str,
    suffix: &'a str,
}

/// Why a custom label pattern was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelTemplateError {
    /// The pattern has no `{name}` placeholder.
    MissingPlaceholder,
    /// The pattern has more than one `{name}` placeholder.
    RepeatedPlaceholder,
    /// Nothing but whitespace follows `{name}`, so the end of the name cannot
    /// be found.
    MissingSuffix,
}

impl fmt::Display for LabelTemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPlaceholder => write!(f, "pattern must contain {NAME_PLACEHOLDER}"),
            Self::RepeatedPlaceholder => {
                write!(f, "pattern must contain {NAME_PLACEHOLDER} only once")
            }
            Self::MissingSuffix => {
                write!(
                    f,
                    "pattern needs text after {NAME_PLACEHOLDER}, e.g. `]` or `:`"
                )
            }
        }
    }
}

impl std::error::Error for LabelTemplateError {}

impl<'a> LabelTemplate<'a> {
    /// Parses a pattern such as `[{name}]`.
    ///
    /// # Errors
    /// See [`LabelTemplateError`].
    pub fn parse(pattern: &'a str) -> Result<Self, LabelTemplateError> {
        let lower = pattern.to_ascii_lowercase();
        let Some(at) = lower.find(NAME_PLACEHOLDER) else {
            return Err(LabelTemplateError::MissingPlaceholder);
        };
        let after = at + NAME_PLACEHOLDER.len();
        if lower[after..].contains(NAME_PLACEHOLDER) {
            return Err(LabelTemplateError::RepeatedPlaceholder);
        }
        // ASCII lowercasing keeps byte offsets, so they index `pattern` too.
        let suffix = &pattern[after..];
        if suffix.trim().is_empty() {
            return Err(LabelTemplateError::MissingSuffix);
        }
        Ok(Self {
            prefix: pattern[..at].trim_start(),
            suffix,
        })
    }

    /// Removes a leading label matching this pattern and returns the dialogue
    /// after it, or `None` when the text does not start with one.
    #[must_use]
    pub fn strip<'t>(&self, text: &'t str) -> Option<&'t str> {
        let text = text.trim_start();
        let rest = &text[match_literal(self.prefix, text)?..];
        rest.char_indices()
            .take(MAX_LABEL_NAME_CHARS + 2)
            .skip(1)
            .find_map(|(idx, _)| {
                let consumed = match_literal(self.suffix, &rest[idx..])?;
                let body = rest[idx + consumed..].trim_start();
                (is_label_name(&rest[..idx]) && !body.is_empty()).then_some(body)
            })
    }
}

/// Byte length of `text`'s prefix that matches `literal`, or `None`.
fn match_literal(literal: &str, text: &str) -> Option<usize> {
    let mut rest = text;
    for expected in literal.chars() {
        if expected.is_whitespace() {
            rest = rest.trim_start();
            continue;
        }
        let actual = rest.chars().next()?;
        if !same_glyph(expected, actual) {
            return None;
        }
        rest = &rest[actual.len_utf8()..];
    }
    Some(text.len() - rest.len())
}

fn same_glyph(expected: char, actual: char) -> bool {
    expected == actual
        || (OPEN_BRACKETS.contains(&expected) && OPEN_BRACKETS.contains(&actual))
        || (CLOSE_BRACKETS.contains(&expected) && CLOSE_BRACKETS.contains(&actual))
        || expected.to_lowercase().eq(actual.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{LabelTemplate, LabelTemplateError};

    fn strip<'t>(pattern: &str, text: &'t str) -> Option<&'t str> {
        LabelTemplate::parse(pattern)
            .expect("valid pattern")
            .strip(text)
    }

    #[test]
    fn rejects_malformed_patterns() {
        assert_eq!(
            LabelTemplate::parse("[NAME]"),
            Err(LabelTemplateError::MissingPlaceholder)
        );
        assert_eq!(
            LabelTemplate::parse("{name}{name}:"),
            Err(LabelTemplateError::RepeatedPlaceholder)
        );
        assert_eq!(
            LabelTemplate::parse("> {name}  "),
            Err(LabelTemplateError::MissingSuffix)
        );
    }

    #[test]
    fn strips_bracket_and_arrow_patterns() {
        assert_eq!(strip("[{name}]", "[Gorman] Długo"), Some("Długo"));
        assert_eq!(strip("[{NAME}]", "(Gorman] Długo"), Some("Długo"));
        assert_eq!(strip("{name} >", "Ken > Tu statek"), Some("Tu statek"));
        assert_eq!(strip("{name} >", "Ken>Tu statek"), Some("Tu statek"));
        assert_eq!(strip("** {name} **", "**Duncan Walpole** Hej"), Some("Hej"));
        assert_eq!(strip("{name} -", "Ai - Our boss"), Some("Our boss"));
    }

    #[test]
    fn takes_the_shortest_name_that_fits() {
        assert_eq!(strip("{name}:", "Ai: Uwaga: idą!"), Some("Uwaga: idą!"));
    }

    #[test]
    fn leaves_non_matching_text_alone() {
        assert_eq!(strip("[{name}]", "Długo zastanawiałem się"), None);
        assert_eq!(strip("{name} >", "Tak, to prawda > nieprawda"), None);
        assert_eq!(strip("[{name}]", "[Gorman]"), None);
    }
}
