use serde::{Deserialize, Serialize};

/// The two toolchain architectures the hook subsystem ships. The app is x64-only and
/// never builds ARM64-native hook artifacts: a 32-bit game image uses [`HookArch::X86`];
/// everything else (x64, or x64/x86 emulated on Windows-on-ARM) uses [`HookArch::X64`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookArch {
    X86,
    X64,
}

impl HookArch {
    /// Lowercase token used in artifact file names and manifest keys (`x86` / `x64`).
    pub fn as_str(self) -> &'static str {
        match self {
            HookArch::X86 => "x86",
            HookArch::X64 => "x64",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_matches_the_lowercase_token() {
        assert_eq!(HookArch::X86.as_str(), "x86");
        assert_eq!(HookArch::X64.as_str(), "x64");
    }

    #[test]
    fn serde_roundtrips_as_lowercase() {
        assert_eq!(serde_json::to_string(&HookArch::X86).unwrap(), "\"x86\"");
        assert_eq!(serde_json::to_string(&HookArch::X64).unwrap(), "\"x64\"");
        assert_eq!(
            serde_json::from_str::<HookArch>("\"x86\"").unwrap(),
            HookArch::X86
        );
        assert_eq!(
            serde_json::from_str::<HookArch>("\"x64\"").unwrap(),
            HookArch::X64
        );
    }
}
