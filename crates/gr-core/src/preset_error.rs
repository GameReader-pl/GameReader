use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::PresetId;

/// Errors raised by the preset I/O layer (`gr-library::PresetLibrary`) and
/// the SQL preset repository. Hand-written `Display`, no `thiserror`.
#[derive(Debug)]
pub enum PresetError {
    /// Another preset with the same content checksum is already installed.
    DuplicateByChecksum(String),
    /// The requested preset id is not in the repository.
    NotFound(PresetId),
    /// Wrapped I/O failure with the path that triggered it.
    IoError {
        /// Filesystem path that triggered the I/O failure.
        path: PathBuf,
        /// Underlying [`std::io::Error`].
        source: io::Error,
    },
    /// JSON (de)serialization failed at the import / repository boundary.
    Serde(serde_json::Error),
    /// SQL `CHECK` constraint violated (genuine constraint, not validation).
    Constraint(String),
    /// On-disk preset JSON is malformed.
    InvalidJson {
        /// Filesystem path that failed to parse.
        path: PathBuf,
        /// Underlying [`serde_json::Error`].
        source: serde_json::Error,
    },
    /// Wrapped database error from the `gr-db` preset repository.
    Database {
        /// Logical table name the failure was raised against.
        table: &'static str,
        /// Underlying driver message.
        message: String,
    },
    /// Disk did not have enough free space to install a preset.
    InsufficientDiskSpace {
        /// Bytes the operation needed.
        required: u64,
        /// Bytes actually available on the target volume.
        available: u64,
    },
    /// The referenced `file_path` no longer points at a parseable
    /// `Preset` JSON (corrupted or wrong shape).
    StaleFile {
        /// Path that is no longer a valid preset body.
        path: PathBuf,
    },
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PresetError::DuplicateByChecksum(checksum) => {
                write!(
                    f,
                    "preset with the same content is already installed (checksum `{checksum}`)"
                )
            }
            PresetError::NotFound(id) => write!(f, "preset `{id}` was not found"),
            PresetError::IoError { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            PresetError::Serde(e) => write!(f, "serialization error: {e}"),
            PresetError::Constraint(message) => {
                write!(f, "preset constraint violation: {message}")
            }
            PresetError::InvalidJson { path, source } => {
                write!(
                    f,
                    "preset file {} is not a valid preset.json: {source}",
                    path.display()
                )
            }
            PresetError::Database { table, message } => {
                write!(f, "preset database error in `{table}`: {message}")
            }
            PresetError::InsufficientDiskSpace {
                required,
                available,
            } => {
                write!(
                    f,
                    "not enough disk space to install preset: need {required} bytes, only {available} available"
                )
            }
            PresetError::StaleFile { path } => {
                write!(
                    f,
                    "preset on-disk body at {} is missing or unreadable",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for PresetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PresetError::IoError { source, .. } => Some(source),
            PresetError::Serde(e) | PresetError::InvalidJson { source: e, .. } => Some(e),
            _ => None,
        }
    }
}

impl From<PresetError> for String {
    fn from(e: PresetError) -> Self {
        e.to_string()
    }
}
