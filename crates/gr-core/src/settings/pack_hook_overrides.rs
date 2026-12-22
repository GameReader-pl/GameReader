use serde::{Deserialize, Serialize};
use specta::Type;

use crate::HookMatchStrategy;

/// Per-pack overrides for HOOK-session matching. `match_strategy` is the
/// authoritative fuzzy-vs-exact switch for the game this pack targets — the
/// runtime default for HOOK is `Exact`, but a pack whose plugin benefits from
/// fuzzy reconciliation (e.g. games where the plugin emits trimmed substrings)
/// can set `WholeText`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct PackHookOverrides {
    /// Override for the HOOK matcher strategy. `None` ⇒ fall back to the
    /// runtime default (`HookMatchStrategy::Exact`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_strategy: Option<HookMatchStrategy>,
}

impl PackHookOverrides {
    /// Always succeeds today (the field type enforces its own constraints).
    pub fn validate(&self) -> Result<(), crate::settings::error::SettingsError> {
        Ok(())
    }

    /// `true` when every override field is `None` — the import path skips
    /// persisting empty overrides.
    pub fn is_empty(&self) -> bool {
        self.match_strategy.is_none()
    }

    /// Clears `match_strategy` when it matches the pack author's own value —
    /// see [`crate::PackSoundOverrides::drop_redundant`] for the rationale.
    pub fn drop_redundant(&mut self, author: Option<&PackHookOverrides>) {
        let Some(author) = author else { return };
        if self.match_strategy == author.match_strategy {
            self.match_strategy = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_redundant_clears_matching_strategy() {
        let author = PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::WholeText),
        };
        let mut user = PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::WholeText),
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.match_strategy, None);
    }

    #[test]
    fn drop_redundant_keeps_differing_strategy() {
        let author = PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::Exact),
        };
        let mut user = PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::WholeText),
        };
        user.drop_redundant(Some(&author));
        assert_eq!(user.match_strategy, Some(HookMatchStrategy::WholeText));
    }
}
