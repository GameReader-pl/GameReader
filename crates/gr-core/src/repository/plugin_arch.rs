use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Target architecture of a hook plugin DLL. Matches the x86/x64 arch matrix of
/// the hook subtitle provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum PluginArch {
    /// 32-bit x86 target process / DLL.
    X86,
    /// 64-bit x64 target process / DLL.
    X64,
}

impl PluginArch {
    /// Lowercase string form (`"x86"` / `"x64"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            PluginArch::X86 => "x86",
            PluginArch::X64 => "x64",
        }
    }
}

impl fmt::Display for PluginArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::PluginArch;

    #[test]
    fn round_trips_str() {
        assert_eq!(PluginArch::X86.as_str(), "x86");
        assert_eq!(PluginArch::X64.as_str(), "x64");
    }

    #[test]
    fn serializes_lowercase() {
        let json = serde_json::to_string(&PluginArch::X64).unwrap();
        assert_eq!(json, "\"x64\"");
    }
}
