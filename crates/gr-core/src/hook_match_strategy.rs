use serde::{Deserialize, Serialize};
use specta::Type;

/// Subtitle-matching strategy for HOOK sessions. Independent of the OCR
/// [`crate::settings::MatchStrategy`] because HOOK and OCR runs coexist in a
/// single dual-capability pack: a pack can pin OCR to typewriter while HOOK
/// stays on exact matching (or flips to fuzzy via this enum). Defaults to
/// `Exact` — the previous hardwired behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum HookMatchStrategy {
    /// Character-exact match (after case/whitespace normalization). Default.
    #[default]
    Exact,
    /// Fuzzy Indel similarity match — useful for HOOK plugins whose text is
    /// trimmed or partially recovered.
    WholeText,
    /// "Starts with" match — fires when the hooked text begins with a pack line
    /// (fuzzy prefix), useful for plugins whose buffer concatenates the line
    /// with following text.
    StartsWith,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_exact() {
        assert_eq!(HookMatchStrategy::default(), HookMatchStrategy::Exact);
    }

    #[test]
    fn serde_roundtrip_lowercase() {
        for (variant, tag) in [
            (HookMatchStrategy::Exact, "\"exact\""),
            (HookMatchStrategy::WholeText, "\"wholetext\""),
            (HookMatchStrategy::StartsWith, "\"startswith\""),
        ] {
            let json = serde_json::to_string(&variant).unwrap();
            assert_eq!(json, tag);
            let back: HookMatchStrategy = serde_json::from_str(&json).unwrap();
            assert_eq!(back, variant);
        }
    }
}
