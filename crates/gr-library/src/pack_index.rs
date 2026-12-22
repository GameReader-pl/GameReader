//! Cached subtitles and positioned audio reads for installed ZIP packs.
//! V5 stores the search inputs and a sorted clip table in compressed blocks.

use std::path::{Path, PathBuf};

use gr_core::{SubtitleEntry, SubtitleId, SubtitlesFile};
use serde::{Deserialize, Serialize};

mod archive_reader;
mod build;
mod clip_table;
mod codec;
mod persistence;
mod read_clip;
#[cfg(test)]
mod tests;

pub use build::read_subtitles_from_zip;
pub(crate) use clip_table::ClipTable;
pub use read_clip::read_clip;

/// How a clip's bytes are stored inside the zip. Only the methods the `zip`
/// crate is built to decode (STORE, DEFLATE) are representable; anything else is
/// recorded as [`ClipCompression::Unsupported`] and fails only when that clip is
/// actually read (matching the pre-sidecar behaviour, where load succeeded and
/// only the bad clip errored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipCompression {
    Stored,
    Deflate,
    Unsupported,
}

/// Where one clip's bytes live inside the zip, plus how to decode them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipLocation {
    /// Offset of the clip's file data (past the local header) from the start of
    /// the zip.
    pub data_start: u64,
    /// Number of stored (possibly compressed) bytes to read at `data_start`.
    pub compressed_size: u64,
    pub compression: ClipCompression,
}

#[derive(Debug, Serialize, Deserialize)]
struct SubtitleRecord<S> {
    id: S,
    text: S,
    normalized: S,
}

struct AudioRecord {
    id: String,
    location: ClipLocation,
}

/// Owned rows during ZIP builds, borrowed rows while loading a sidecar.
#[derive(Debug, Serialize, Deserialize)]
pub struct SidecarIndex<S = String> {
    language: Option<String>,
    subtitles: Vec<SubtitleRecord<S>>,
    audio: ClipTable,
}

type LoadedIndex = (SubtitlesFile, ClipTable);

impl<S: AsRef<str> + Into<String>> SidecarIndex<S> {
    /// Consume the index into the two runtime structures a loaded pack needs: the
    /// searchable [`SubtitlesFile`] and the sorted clip table for clip reads.
    /// Reuses owned display strings and IDs when rebuilding from JSON.
    #[must_use]
    pub fn into_loaded(self) -> LoadedIndex {
        let mut entries = Vec::with_capacity(self.subtitles.len());
        let mut normalized = Vec::with_capacity(self.subtitles.len());
        for record in self.subtitles {
            entries.push(SubtitleEntry {
                id: SubtitleId::new(record.id),
                text: record.text.into(),
                texts: Default::default(),
            });
            normalized.push(record.normalized);
        }
        let subtitles = SubtitlesFile::from_indexed(entries, normalized);

        (subtitles, self.audio)
    }
}

/// Sidecar path for a pack's zip: a fixed-name sibling file, `subtitles.gri`,
/// next to the zip in the pack's own install folder.
pub fn sidecar_path_for_zip(zip_path: &Path) -> PathBuf {
    zip_path
        .parent()
        .expect("zip path has a parent directory")
        .join("subtitles.gri")
}

/// Path of a language-specific sidecar. If `language` is `None` the legacy
/// `subtitles.gri` path is used; otherwise it is `subtitles.<lang>.gri` so a
/// pack can keep sidecars for multiple languages without rebuilding on switch.
pub fn sidecar_path_for_zip_language(zip_path: &Path, language: Option<&str>) -> PathBuf {
    let parent = zip_path.parent().expect("zip path has a parent directory");
    match language {
        Some(lang) if !lang.is_empty() => parent.join(format!("subtitles.{lang}.gri")),
        _ => parent.join("subtitles.gri"),
    }
}
