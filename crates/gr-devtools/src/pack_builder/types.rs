//! Types for the pack builder.
//!
//! All Tauri-crossable types (`PackBuildOutput`) and the builder's error /
//! progress-callback vocabulary live here. Serialise-with helpers for the
//! u32-clamped `file_size_bytes` field sit next to the
//! struct they belong to so adding a new u64 export doesn't require
//! editing three files.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

/// Progress callback signature: `(bytes_done, bytes_total, files_done,
/// files_total)`. The byte pair mirrors
/// `gr_core::repository::artifact_downloader::ProgressCallback`; the file
/// pair is the count of pack entries (manifest, subtitles, each audio
/// clip, preset, settings, plugin, each image) written into the zip so far — the
/// wizard renders both a byte progress bar and a "N / M files" label.
pub type ProgressCallback<'a> = dyn Fn(u64, Option<u64>, u32, u32) + Send + Sync + 'a;

/// Result of [`super::build_pack_from_dir`].
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackBuildOutput {
    /// Lowercase blake3 hex digest of the produced zip, computed during the
    /// single write pass — never a re-read of the finished file.
    pub checksum: String,
    /// Total size of the produced zip in bytes (u32-clamped for TS export;
    /// the underlying value is `u64` so multi-GB packs survive the
    /// round-trip).
    #[specta(type = u32)]
    #[serde(
        serialize_with = "serialize_artifact_size",
        deserialize_with = "deserialize_artifact_size"
    )]
    pub file_size_bytes: u64,
}

#[derive(Debug)]
pub enum PackBuildError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Zip(String),
    MissingManifest,
    InvalidManifest(String),
    /// The resolved folder has neither `preset.json` nor `plugin.dll`.
    MissingCapability,
    /// The validation-style allowlist sweep rejected the folder.
    InvalidLayout(String),
}

impl fmt::Display for PackBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackBuildError::Io { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            PackBuildError::Zip(m) => write!(f, "zip error: {m}"),
            PackBuildError::MissingManifest => write!(f, "missing required manifest.json"),
            PackBuildError::InvalidManifest(m) => write!(f, "invalid manifest: {m}"),
            PackBuildError::MissingCapability => write!(
                f,
                "a pack must embed at least one of preset.json or plugin.dll"
            ),
            PackBuildError::InvalidLayout(m) => write!(f, "invalid pack layout: {m}"),
        }
    }
}

impl std::error::Error for PackBuildError {}

impl From<PackBuildError> for String {
    fn from(e: PackBuildError) -> Self {
        e.to_string()
    }
}

/// Internal helper — produces an `Io` variant without forcing every callsite
/// to spell out the `path.to_path_buf()` chain.
pub(crate) fn io_err(path: &Path, source: io::Error) -> PackBuildError {
    PackBuildError::Io {
        path: path.to_path_buf(),
        source,
    }
}

pub fn serialize_artifact_size<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let clamped = u32::try_from(*value).unwrap_or(u32::MAX);
    serializer.serialize_u32(clamped)
}

pub fn deserialize_artifact_size<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = u32::deserialize(deserializer)?;
    Ok(u64::from(value))
}
