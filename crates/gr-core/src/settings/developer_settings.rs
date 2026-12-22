use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;

/// Developer-mode toggle. When enabled, the `/developer/*` tools are
/// reachable from the top nav and the developer log-level override becomes
/// editable.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct DeveloperSettings {
    /// Whether developer mode is enabled.
    pub developer_mode: bool,
}

impl DeveloperSettings {
    /// Always succeeds — the toggle is a plain bool. Kept for symmetry with
    /// the other categories' `validate` methods.
    pub fn validate(&self) -> Result<(), SettingsError> {
        Ok(())
    }
}
