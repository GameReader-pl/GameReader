//! Text cleanup for RAGE-engine games (GTA / Red Dead Redemption). Subtitle strings arrive
//! wrapped in `~TAG~` formatting codes, may contain a `~COLOR_SUBTITLE_SPEAKER~Name:  `
//! prefix, and may pack several lines separated by `~n~`. [`RageTextProcessor`] strips the
//! tags, drops the speaker prefix, splits on `~n~`, and de-duplicates consecutive lines.

/// Processes one raw RAGE subtitle string into zero or more clean display lines.
#[derive(Debug)]
pub struct RageTextProcessor {
    has_speaker: bool,
}

impl RageTextProcessor {
    /// Build a processor for `raw` (notes whether it carries a speaker-color tag).
    pub fn new(raw: &str) -> Self {
        Self {
            has_speaker: raw.contains("~COLOR_SUBTITLE_SPEAKER~"),
        }
    }

    /// Clean and split `raw` into display lines (empty for noise / too-short input).
    pub fn process(&self, raw: &str) -> Vec<String> {
        if raw.len() <= 2 {
            return Vec::new();
        }

        let mut results: Vec<String> = Vec::new();
        for segment in raw.split("~n~") {
            let mut cleaned = strip_rage_tags(segment);
            if self.has_speaker {
                cleaned = remove_speaker(&cleaned);
            }
            let cleaned = cleaned.trim().to_string();
            if cleaned.is_empty() || results.last() == Some(&cleaned) {
                continue;
            }
            results.push(cleaned);
        }
        results
    }
}

fn strip_rage_tags(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut inside = false;
    for ch in text.chars() {
        match (inside, ch) {
            (false, '~') => inside = true,
            (true, '~') => inside = false,
            (false, _) => result.push(ch),
            (true, _) => {}
        }
    }
    result
}

fn remove_speaker(text: &str) -> String {
    match text.find(":  ") {
        Some(idx) => text[idx + 3..].to_string(),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_and_speaker() {
        assert_eq!(strip_rage_tags("~COLOR_YELLOW~Hello~0~"), "Hello");
        assert_eq!(
            strip_rage_tags("~COLOR_RED~Bold~0~ ~COLOR_BLUE~Text~0~"),
            "Bold Text"
        );
        assert_eq!(
            remove_speaker("Arthur Morgan:  How are you?"),
            "How are you?"
        );
        assert_eq!(remove_speaker("Just some text"), "Just some text");
    }

    #[test]
    fn process_strips_tags_and_speaker_prefix() {
        let raw = "~COLOR_SUBTITLE_SPEAKER~Arthur:  ~COLOR_YELLOW~Hello~0~";
        assert_eq!(RageTextProcessor::new(raw).process(raw), vec!["Hello"]);
    }

    #[test]
    fn process_splits_and_dedups_on_tilde_n() {
        let raw = "~z~First.~n~~m~Second.~n~~z~Second.";
        assert_eq!(
            RageTextProcessor::new(raw).process(raw),
            vec!["First.", "Second."]
        );
    }

    #[test]
    fn process_ignores_short_or_tag_only_input() {
        assert!(RageTextProcessor::new("ab").process("ab").is_empty());
        assert!(RageTextProcessor::new("~n~").process("~n~").is_empty());
    }
}
