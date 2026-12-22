use super::bracket_prefix::strip_bracket_prefix;
use super::config::{SpeakerLabel, SpeakerLabelPattern};
use super::label_template::LabelTemplate;
use super::name_line::is_name_line;
use crate::strip_speaker_prefix;

/// The text rules of one ROI's speaker-label config, ready to run per line.
///
/// Built per frame from the preset; borrowing the custom patterns keeps that
/// allocation-free unless the ROI has custom patterns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeakerLabelRules<'a> {
    colon: bool,
    bracket: bool,
    name_line: bool,
    templates: Vec<LabelTemplate<'a>>,
}

impl<'a> SpeakerLabelRules<'a> {
    /// The rules a legacy `strip_speaker_prefix: true` preset always had:
    /// `Name:` only.
    #[must_use]
    pub fn legacy_colon() -> Self {
        Self {
            colon: true,
            ..Self::default()
        }
    }

    /// Rules for `label`. Patterns that fail to parse are skipped here;
    /// [`SpeakerLabel::validate`] rejects them when the preset is saved.
    #[must_use]
    pub fn from_label(label: &'a SpeakerLabel) -> Self {
        Self {
            colon: label.has(SpeakerLabelPattern::ColonPrefix),
            bracket: label.has(SpeakerLabelPattern::BracketPrefix),
            name_line: label.has(SpeakerLabelPattern::NameLine),
            templates: label
                .custom_patterns
                .iter()
                .filter_map(|p| LabelTemplate::parse(p).ok())
                .collect(),
        }
    }

    /// Whether no text rule is enabled.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.colon && !self.bracket && !self.name_line && self.templates.is_empty()
    }

    /// Whether the separate-name-line rule is enabled.
    #[must_use]
    pub fn name_line(&self) -> bool {
        self.name_line
    }

    /// Removes an inline label from the start of one line. Custom patterns
    /// run first (the author wrote them for this game), then brackets, then
    /// the colon rule, whose `!` tolerance makes it the loosest.
    #[must_use]
    pub fn strip_prefix<'t>(&self, text: &'t str) -> Option<&'t str> {
        if let Some(body) = self.templates.iter().find_map(|t| t.strip(text)) {
            return Some(body);
        }
        if self.bracket {
            if let Some(body) = strip_bracket_prefix(text) {
                return Some(body);
            }
        }
        if self.colon {
            return strip_speaker_prefix(text);
        }
        None
    }

    /// Whether `line`, sitting above `next`, is a speaker name on its own
    /// line. Always `false` unless the name-line rule is enabled.
    #[must_use]
    pub fn is_name_line(&self, line: &str, next: &str, layout_evidence: bool) -> bool {
        self.name_line && is_name_line(line, next, layout_evidence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_rules_strip_only_the_colon_form() {
        let rules = SpeakerLabelRules::legacy_colon();
        assert_eq!(rules.strip_prefix("Eredin: Hej"), Some("Hej"));
        assert_eq!(rules.strip_prefix("[Gorman] Hej"), None);
        assert!(!rules.is_name_line("Diana", "Hej, hej.", false));
    }

    #[test]
    fn default_label_strips_nothing() {
        let label = SpeakerLabel::default();
        let rules = SpeakerLabelRules::from_label(&label);
        assert_eq!(rules.strip_prefix("Eredin: Hej"), None);
        assert_eq!(rules.strip_prefix("[Gorman] Hej"), None);
        assert!(!rules.name_line());
    }

    #[test]
    fn colon_and_bracket_patterns_strip_their_shapes() {
        let label = SpeakerLabel {
            patterns: vec![
                SpeakerLabelPattern::ColonPrefix,
                SpeakerLabelPattern::BracketPrefix,
            ],
            ..SpeakerLabel::default()
        };
        let rules = SpeakerLabelRules::from_label(&label);
        assert_eq!(rules.strip_prefix("Eredin: Hej"), Some("Hej"));
        assert_eq!(rules.strip_prefix("[Gorman] Hej"), Some("Hej"));
        assert!(!rules.name_line());
    }

    #[test]
    fn custom_patterns_run_first() {
        let label = SpeakerLabel {
            patterns: Vec::new(),
            custom_patterns: vec!["{name} >".to_owned()],
            line_color: None,
        };
        let rules = SpeakerLabelRules::from_label(&label);
        assert_eq!(rules.strip_prefix("Ken > Tu statek"), Some("Tu statek"));
        assert_eq!(rules.strip_prefix("Ken: Tu statek"), None);
    }

    #[test]
    fn empty_label_has_no_rules() {
        let label = SpeakerLabel {
            patterns: Vec::new(),
            custom_patterns: Vec::new(),
            line_color: None,
        };
        assert!(SpeakerLabelRules::from_label(&label).is_empty());
    }
}
