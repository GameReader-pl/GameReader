use std::fmt;
use std::io;
use std::path::PathBuf;

use super::repository_id::RepositoryId;

/// Errors raised by the repository layer (URL validation, catalog fetch,
/// artifact download, install). Hand-written `Display`, no `thiserror`.
#[derive(Debug)]
pub enum RepositoryError {
    /// A repository with this URL is already added.
    DuplicateUrl(String),
    /// The requested mutation targets the backend-owned official repository,
    /// which cannot be disabled, removed, or edited.
    ProtectedBuiltIn,
    /// No repository with this id was found.
    NotFound(RepositoryId),
    /// HTTP request to the repository failed.
    Http(String),
    /// Index `schema_version` major is not supported by this build.
    UnsupportedSchemaVersion {
        /// The full `schema_version` string the index declared.
        found: String,
    },
    /// Downloaded artifact's blake3 checksum does not match the catalog's
    /// declared digest.
    ChecksumMismatch {
        /// blake3 digest advertised by the catalog.
        expected: String,
        /// blake3 digest computed during the streaming download.
        actual: String,
    },
    /// Entry requires a newer app version than the running build.
    IncompatibleAppVersion {
        /// Minimum app version the entry declares.
        required: String,
        /// The running build's version string.
        current: String,
    },
    /// An update was requested for an entry that has no install ledger row
    /// (never installed, or already uninstalled).
    NotInstalled {
        /// Repository the entry belongs to.
        repository_id: RepositoryId,
        /// Catalog entry id.
        entry_id: uuid::Uuid,
    },
    /// Failed to parse the catalog JSON.
    Parse(String),
    /// Wrapped I/O failure with the path that triggered it.
    Io {
        /// Filesystem path that triggered the I/O failure.
        path: PathBuf,
        /// Underlying [`std::io::Error`].
        source: io::Error,
    },
    /// Wrapped database error from `gr-db`.
    Database {
        /// Logical table name the failure was raised against.
        table: &'static str,
        /// Underlying driver message.
        message: String,
    },
}

impl fmt::Display for RepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RepositoryError::DuplicateUrl(url) => {
                write!(f, "repository with URL `{url}` already exists")
            }
            RepositoryError::ProtectedBuiltIn => {
                f.write_str("the built-in GameReader Official repository cannot be disabled, removed, or edited")
            }
            RepositoryError::NotFound(id) => write!(f, "repository `{id}` was not found"),
            RepositoryError::Http(message) => write!(f, "repository request failed: {message}"),
            RepositoryError::UnsupportedSchemaVersion { found } => {
                write!(
                    f,
                    "unsupported index schema_version `{found}` (this build supports major 1)"
                )
            }
            RepositoryError::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "downloaded artifact checksum mismatch: expected `{expected}`, got `{actual}`"
                )
            }
            RepositoryError::IncompatibleAppVersion { required, current } => {
                write!(
                    f,
                    "entry requires app version `{required}`, but this build is `{current}`"
                )
            }
            RepositoryError::NotInstalled {
                repository_id,
                entry_id,
            } => {
                write!(
                    f,
                    "entry `{entry_id}` in repository `{repository_id}` is not installed"
                )
            }
            RepositoryError::Parse(message) => write!(f, "failed to parse index: {message}"),
            RepositoryError::Io { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            RepositoryError::Database { table, message } => {
                write!(f, "repository database error in `{table}`: {message}")
            }
        }
    }
}

impl std::error::Error for RepositoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RepositoryError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::RepositoryId;

    #[test]
    fn display_covers_every_variant() {
        let _ = RepositoryError::DuplicateUrl("https://x".into()).to_string();
        let _ = RepositoryError::ProtectedBuiltIn.to_string();
        let _ = RepositoryError::NotFound(RepositoryId::new()).to_string();
        let _ = RepositoryError::Http("timeout".into()).to_string();
        let _ = RepositoryError::UnsupportedSchemaVersion {
            found: "2.0.0".into(),
        }
        .to_string();
        let _ = RepositoryError::ChecksumMismatch {
            expected: "a".into(),
            actual: "b".into(),
        }
        .to_string();
        let _ = RepositoryError::IncompatibleAppVersion {
            required: "2.0.0".into(),
            current: "1.0.0".into(),
        }
        .to_string();
        let _ = RepositoryError::NotInstalled {
            repository_id: RepositoryId::new(),
            entry_id: uuid::Uuid::new_v4(),
        }
        .to_string();
        let _ = RepositoryError::Parse("bad json".into()).to_string();
        let _ = RepositoryError::Io {
            path: PathBuf::from("/tmp/x"),
            source: io::Error::new(io::ErrorKind::NotFound, "nope"),
        }
        .to_string();
        let _ = RepositoryError::Database {
            table: "repositories",
            message: "dead".into(),
        }
        .to_string();
    }
}
