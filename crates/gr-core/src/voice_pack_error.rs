use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::voice_pack_id::VoicePackId;

/// Errors raised by the voice-pack import / library / repository layers.
/// Hand-written `Display`, no `thiserror` (mirrors `PresetError`).
#[derive(Debug)]
pub enum VoicePackError {
    /// Another pack with the same content checksum is already installed.
    DuplicateByChecksum(String),
    /// The requested voice pack id is not in the repository.
    NotFound(VoicePackId),
    /// Wrapped I/O failure with the path that triggered it.
    IoError {
        /// Filesystem path that triggered the I/O failure.
        path: PathBuf,
        /// Underlying [`std::io::Error`].
        source: io::Error,
    },
    /// SQL `CHECK` constraint violated (genuine constraint, not validation).
    Constraint(String),
    /// Pack archive is missing the required `manifest.json` entry.
    MissingManifest,
    /// A field of `manifest.json` failed parsing / validation.
    InvalidManifest {
        /// Manifest field name that failed validation.
        field: &'static str,
        /// Human-readable reason string.
        reason: String,
    },
    /// Pack archive is not a valid zip (bad signature, truncated, etc.).
    InvalidZip(String),
    /// The embedded `preset.json` could not be parsed as a `Preset`.
    InvalidPreset(String),
    /// The pack-authored `settings.json` could not be parsed or failed
    /// validation. Mirrors `InvalidPreset`.
    InvalidSettings(String),
    /// The embedded `plugin.dll` is not a recognized PE image / arch.
    InvalidPlugin(String),
    /// A pack embeds neither a `preset.json` nor a `plugin.dll`, so it enables
    /// no subtitle source.
    MissingCapability,
    /// Wrapped database error from the `gr-db` voice-pack repository.
    Database {
        /// Logical table name the failure was raised against.
        table: &'static str,
        /// Underlying driver message.
        message: String,
    },
    /// Disk did not have enough free space to import / extract a pack.
    InsufficientDiskSpace {
        /// Bytes the operation needed.
        required: u64,
        /// Bytes actually available on the target volume.
        available: u64,
    },
}

impl fmt::Display for VoicePackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VoicePackError::DuplicateByChecksum(checksum) => {
                write!(
                    f,
                    "voice pack with the same content is already imported (checksum `{checksum}`)"
                )
            }
            VoicePackError::NotFound(id) => {
                write!(f, "voice pack `{id}` was not found")
            }
            VoicePackError::IoError { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            VoicePackError::Constraint(message) => {
                write!(f, "voice pack constraint violation: {message}")
            }
            VoicePackError::MissingManifest => {
                write!(f, "voice pack archive is missing manifest.json")
            }
            VoicePackError::InvalidManifest { field, reason } => {
                write!(f, "invalid manifest field `{field}`: {reason}")
            }
            VoicePackError::InvalidZip(message) => {
                write!(f, "voice pack archive is not a valid zip: {message}")
            }
            VoicePackError::InvalidPreset(message) => {
                write!(f, "embedded preset.json is invalid: {message}")
            }
            VoicePackError::InvalidSettings(message) => {
                write!(f, "embedded settings.json is invalid: {message}")
            }
            VoicePackError::InvalidPlugin(message) => {
                write!(f, "embedded plugin.dll is invalid: {message}")
            }
            VoicePackError::MissingCapability => {
                write!(
                    f,
                    "voice pack embeds neither preset.json nor plugin.dll (no source enabled)"
                )
            }
            VoicePackError::Database { table, message } => {
                write!(f, "voice pack database error in `{table}`: {message}")
            }
            VoicePackError::InsufficientDiskSpace {
                required,
                available,
            } => {
                write!(
                    f,
                    "not enough disk space to import voice pack: need {required} bytes, only {available} available"
                )
            }
        }
    }
}

impl std::error::Error for VoicePackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            VoicePackError::IoError { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_covers_every_variant() {
        let _ = VoicePackError::DuplicateByChecksum("abc".to_owned()).to_string();
        let _ = VoicePackError::NotFound(VoicePackId::new()).to_string();
        let _ = VoicePackError::Constraint("c".to_owned()).to_string();
        let _ = format!(
            "{}",
            VoicePackError::IoError {
                path: PathBuf::from("/tmp/missing"),
                source: io::Error::new(io::ErrorKind::NotFound, "nope"),
            }
        );
        let _ = VoicePackError::MissingManifest.to_string();
        let _ = VoicePackError::InvalidManifest {
            field: "version",
            reason: "not semver".to_owned(),
        }
        .to_string();
        let _ = VoicePackError::InvalidZip("bad signature".to_owned()).to_string();
        let _ = VoicePackError::InvalidPreset("bad".to_owned()).to_string();
        let _ = VoicePackError::InvalidSettings("bad".to_owned()).to_string();
        let _ = VoicePackError::InvalidPlugin("bad".to_owned()).to_string();
        let _ = VoicePackError::MissingCapability.to_string();
        let _ = VoicePackError::Database {
            table: "voice_packs",
            message: "dead".to_owned(),
        }
        .to_string();
        let _ = VoicePackError::InsufficientDiskSpace {
            required: 100,
            available: 50,
        }
        .to_string();
    }
}
