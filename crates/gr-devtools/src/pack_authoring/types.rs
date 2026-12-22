use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use gr_core::ManifestRequirement;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackManifestInput {
    pub name: String,
    pub version: String,
    pub author: String,
    pub tts_engine: String,
    pub tts_voice: Option<String>,
    pub locale: Option<String>,
    pub description: Option<String>,
    pub requirements: Vec<ManifestRequirement>,
}

/// Output format for the imported pack cover image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub enum CoverFormat {
    /// Lossy JPEG, compact and suitable for photographic art.
    Jpeg,
    /// Lossless PNG, suitable for illustrations with transparency or sharp edges.
    Png,
}

/// Pixel-space crop rectangle applied to the source image before the final
/// 460×215 cover resize. Coordinates are clamped to the source bounds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub struct CoverCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub enum PackAuthoringError {
    Io { path: PathBuf, source: io::Error },
    InvalidManifest(String),
    InvalidSettings(String),
    InvalidSubtitles(String),
    InvalidInput(String),
}

impl fmt::Display for PackAuthoringError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "I/O error at {}: {source}", path.display())
            }
            Self::InvalidManifest(message) => write!(formatter, "invalid manifest: {message}"),
            Self::InvalidSettings(message) => write!(formatter, "invalid settings: {message}"),
            Self::InvalidSubtitles(message) => write!(formatter, "invalid subtitles: {message}"),
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
        }
    }
}

impl std::error::Error for PackAuthoringError {}

impl From<PackAuthoringError> for String {
    fn from(error: PackAuthoringError) -> Self {
        error.to_string()
    }
}

pub(super) fn io_err(path: &Path, source: io::Error) -> PackAuthoringError {
    PackAuthoringError::Io {
        path: path.to_path_buf(),
        source,
    }
}
