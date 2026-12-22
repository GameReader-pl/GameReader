use serde::{Deserialize, Serialize};
use specta::Type;

/// User-facing OCR subtitle-matching strategy. Resolved into a
/// [`crate::MatchingMode`] by the composition root at session start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum MatchStrategy {
    /// Fuzzy Indel similarity (rapidfuzz), whole-text scan. Default.
    #[default]
    WholeText,
    /// "Starts with" matcher — fires when the detected text begins with a pack
    /// line (fuzzy prefix), tolerating trailing content after the line.
    StartsWith,
    /// Typewriter matcher — grows detections by prefix scan, finalizes on
    /// an idle deadline.
    Typewriter,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_whole_text() {
        assert_eq!(MatchStrategy::default(), MatchStrategy::WholeText);
    }

    #[test]
    fn serde_roundtrip_lowercase() {
        for (variant, tag) in [
            (MatchStrategy::WholeText, "\"wholetext\""),
            (MatchStrategy::StartsWith, "\"startswith\""),
            (MatchStrategy::Typewriter, "\"typewriter\""),
        ] {
            let json = serde_json::to_string(&variant).unwrap();
            assert_eq!(json, tag);
            let back: MatchStrategy = serde_json::from_str(&json).unwrap();
            assert_eq!(back, variant);
        }
    }
}
