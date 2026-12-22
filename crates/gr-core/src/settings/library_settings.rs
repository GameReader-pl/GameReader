use serde::{Deserialize, Serialize};
use specta::Type;

/// Where the voice-pack library (`library/` tree — pack zips, extracted
/// plugins, images, sidecar indexes) is stored on disk. The settings
/// database itself is not affected by this setting; it always stays under
/// the fixed OS app-data directory (see `gr-tauri`'s `library_paths` module).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
pub struct LibrarySettings {
    /// Absolute path to the library root. `None` means the default location
    /// (the OS app-data directory) is used.
    pub library_path: Option<String>,
}

impl LibrarySettings {
    /// Validates that a configured path, if present, is absolute. A relative
    /// path would resolve differently depending on the process's current
    /// working directory, which is not what a persisted setting should do.
    pub fn validate(&self) -> Result<(), crate::settings::error::SettingsError> {
        if let Some(path) = &self.library_path {
            if !std::path::Path::new(path).is_absolute() {
                return Err(crate::settings::error::SettingsError::Constraint(format!(
                    "library_path must be an absolute path, got `{path}`"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_unset() {
        assert_eq!(LibrarySettings::default().library_path, None);
    }

    #[test]
    fn relative_path_is_rejected() {
        let s = LibrarySettings {
            library_path: Some("relative/path".to_owned()),
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn absolute_path_is_accepted() {
        // `std::env::temp_dir()` is absolute on every target; a literal
        // `C:/...` path is not absolute on Unix and made this test
        // platform-dependent.
        let s = LibrarySettings {
            library_path: Some(
                std::env::temp_dir()
                    .join("gamereader-library")
                    .display()
                    .to_string(),
            ),
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn serde_roundtrip() {
        let s = LibrarySettings {
            library_path: Some("/mnt/data/library".to_owned()),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: LibrarySettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }
}
