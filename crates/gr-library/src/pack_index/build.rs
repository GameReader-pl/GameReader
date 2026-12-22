use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use gr_core::{SessionError, SubtitleEntry, SubtitlesFile};
use zip::CompressionMethod;

use super::archive_reader::ArchiveReader;
use super::{AudioRecord, ClipCompression, ClipLocation, ClipTable, SidecarIndex, SubtitleRecord};

/// Read a searchable subtitle document from an open pack ZIP.
pub fn read_subtitles_from_zip(
    archive: &mut zip::ZipArchive<File>,
) -> Result<SubtitlesFile, SessionError> {
    let (entries, normalized) = read_parts(archive, None)?;
    Ok(SubtitlesFile::from_indexed(entries, normalized))
}

fn read_parts(
    archive: &mut zip::ZipArchive<impl Read + Seek>,
    language: Option<&str>,
) -> Result<(Vec<SubtitleEntry>, Vec<String>), SessionError> {
    let entry = archive
        .by_name("subtitles.json")
        .map_err(|_| SessionError::Load("archive is missing subtitles.json".to_owned()))?;
    SubtitlesFile::read_index_parts(BufReader::new(entry), language)
        .map_err(|e| SessionError::Load(format!("subtitles.json: {e}")))
}

impl SidecarIndex {
    /// Parse a pack `.zip` into an index for the requested subtitle language.
    /// This is the **one-time** cost that the sidecar exists to avoid on every
    /// later load: it opens the zip via the `zip` crate (parsing the central
    /// directory), reads `subtitles.json`, normalizes the selected language, and
    /// records each clip's byte range.
    pub fn build_from_zip(zip_path: &Path, language: Option<&str>) -> Result<Self, SessionError> {
        let file = File::open(zip_path)
            .map_err(|e| SessionError::Load(format!("{}: {e}", zip_path.display())))?;
        let mut archive = zip::ZipArchive::new(ArchiveReader::new(file))
            .map_err(|e| SessionError::Load(format!("{}: {e}", zip_path.display())))?;

        let (entries_for_language, normalized) = read_parts(&mut archive, language)?;
        let subtitles: Vec<_> = entries_for_language
            .into_iter()
            .zip(normalized)
            .map(|(entry, normalized)| SubtitleRecord {
                id: entry.id.as_str().to_owned(),
                text: entry.text,
                normalized,
            })
            .collect();

        // Resolve local headers without constructing a decoder for every clip.
        let mut audio = Vec::new();
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).map_err(|e| {
                SessionError::Load(format!("{}: entry {i}: {e}", zip_path.display()))
            })?;
            let name = entry.name().map_err(|e| {
                SessionError::Load(format!("{}: entry {i}: {e}", zip_path.display()))
            })?;
            let Some(id) = clip_id_from_name(&name) else {
                continue;
            };
            if entry.encrypted() {
                return Err(SessionError::Load(format!(
                    "{}: encrypted audio entry {i}",
                    zip_path.display()
                )));
            }
            let data_start = entry.data_start().ok_or_else(|| {
                SessionError::Load(format!(
                    "{}: entry {i}: zip crate did not resolve data_start",
                    zip_path.display()
                ))
            })?;
            let compression = match entry.compression() {
                CompressionMethod::Stored => ClipCompression::Stored,
                CompressionMethod::Deflated => ClipCompression::Deflate,
                _ => ClipCompression::Unsupported,
            };
            audio.push(AudioRecord {
                id,
                location: ClipLocation {
                    data_start,
                    compressed_size: entry.compressed_size(),
                    compression,
                },
            });
        }

        Ok(Self {
            audio: ClipTable::build(&subtitles, audio)?,
            language: language.map(|s| s.to_owned()),
            subtitles,
        })
    }
}

/// Extract `id` from an `audio/{id}.opus` entry name, or `None` for anything else
/// (directories, `subtitles.json`, `manifest.json`, nested paths). Rejects an
/// empty id and any `id` containing a `/` so only flat clip entries match.
pub(super) fn clip_id_from_name(name: &str) -> Option<String> {
    let rest = name.strip_prefix("audio/")?;
    let id = rest.strip_suffix(".opus")?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    Some(id.to_owned())
}
