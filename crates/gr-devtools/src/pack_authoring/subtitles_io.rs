//! Read/write `subtitles.json` for the wizard's Napisy step, plus the helpers
//! that turn plain text (one line per subtitle) or an arbitrary file into the
//! canonical `{ "entries": [{ "id", "text" }] }` shape.
//!
//! Everything here streams: a pack can hold **150k+** entries, so we
//! deserialize straight into DTOs (no `serde_json::Value` DOM, no runtime
//! `SubtitlesFile` index with its normalized char-arena) and serialize through
//! a `BufWriter` (no whole-document `String` built in memory).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use gr_core::SUBTITLES_ENTRY;
use serde::{Deserialize, Serialize};
use specta::Type;

use super::types::{io_err, PackAuthoringError};

/// A single subtitle row as edited in the wizard and stored in `subtitles.json`.
/// Deliberately plain strings (not the runtime `SubtitleId`) so it crosses the
/// Tauri boundary cheaply.
///
/// The legacy `text` field is the default/fallback value. Per-language variants
/// are stored as `text_<lang>` in `texts` (e.g. `text_pl`, `text_en`). When
/// serializing, entries that only need a single language still emit the plain
/// `text` field for backwards compatibility; multi-language entries emit both
/// `text` and the `text_*` keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SubtitleEntryDto {
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(flatten, default)]
    pub texts: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    entries: Vec<SubtitleEntryDto>,
}

#[derive(Serialize)]
struct OutFile<'a> {
    entries: &'a [SubtitleEntryDto],
}

/// Reads `<dir>/subtitles.json`, returning an empty list when the file is
/// absent (a pack with no subtitles yet). Streams the parse — no intermediate
/// `Value` tree.
fn fallback_text(entry: &mut SubtitleEntryDto) {
    if !entry.text.is_empty() {
        return;
    }
    let languages: Vec<String> = entry.texts.keys().cloned().collect();
    if let Some(lang) = gr_core::default_language(&languages) {
        if let Some(t) = entry.texts.get(&lang) {
            entry.text.clone_from(t);
        }
    }
}

pub fn read_pack_subtitles(dir: &Path) -> Result<Vec<SubtitleEntryDto>, PackAuthoringError> {
    let path = dir.join(SUBTITLES_ENTRY);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let file = File::open(&path).map_err(|error| io_err(&path, error))?;
    let mut raw: RawFile = serde_json::from_reader(BufReader::new(file))
        .map_err(|error| PackAuthoringError::InvalidSubtitles(error.to_string()))?;
    for entry in &mut raw.entries {
        fallback_text(entry);
    }
    Ok(raw.entries)
}

/// Loads subtitles from an arbitrary file the dev pointed at: a `.txt` is read
/// as one-subtitle-per-line (see [`subtitles_from_lines`]); anything else is
/// parsed as a `subtitles.json` document.
pub fn read_subtitles_from_path(path: &Path) -> Result<Vec<SubtitleEntryDto>, PackAuthoringError> {
    let is_txt = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    if is_txt {
        let text = std::fs::read_to_string(path).map_err(|error| io_err(path, error))?;
        return Ok(subtitles_from_lines(&text, None));
    }
    let file = File::open(path).map_err(|error| io_err(path, error))?;
    let mut raw: RawFile = serde_json::from_reader(BufReader::new(file))
        .map_err(|error| PackAuthoringError::InvalidSubtitles(error.to_string()))?;
    for entry in &mut raw.entries {
        fallback_text(entry);
    }
    Ok(raw.entries)
}

/// Writes `entries` to `<dir>/subtitles.json`, pretty-printed and streamed
/// through a `BufWriter`. Rejects empty ids up front (the runtime loader
/// rejects them too), so an unusable file is never persisted.
pub fn write_pack_subtitles(
    dir: &Path,
    entries: &[SubtitleEntryDto],
) -> Result<(), PackAuthoringError> {
    let mut ids = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        if !super::clip_id::safe_id(&entry.id) || !ids.insert(entry.id.to_lowercase()) {
            return Err(PackAuthoringError::InvalidSubtitles(format!(
                "Nieprawidłowe lub powtórzone ID: {}",
                entry.id
            )));
        }
        if entry.id.trim().is_empty() {
            return Err(PackAuthoringError::InvalidSubtitles(format!(
                "wpis #{} ma pusty identyfikator",
                index + 1
            )));
        }
        if entry.text.is_empty() && entry.texts.is_empty() {
            return Err(PackAuthoringError::InvalidSubtitles(format!(
                "wpis #{} nie ma tekstu",
                index + 1
            )));
        }
    }
    let path = dir.join(SUBTITLES_ENTRY);
    let file = File::create(&path).map_err(|error| io_err(&path, error))?;
    serde_json::to_writer_pretty(BufWriter::new(file), &OutFile { entries })
        .map_err(|error| PackAuthoringError::InvalidSubtitles(error.to_string()))
}

/// Converts plain text — one subtitle per line — into entries, assigning
/// sequential ids `subtitle_0000001`, `subtitle_0000002`, … Blank/whitespace
/// lines are dropped; each kept line is trimmed. `language` controls the JSON
/// key: `None` writes `text`, `Some("pl")` writes only `text_pl`, etc.
#[must_use]
pub fn subtitles_from_lines(text: &str, language: Option<&str>) -> Vec<SubtitleEntryDto> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .enumerate()
        .map(|(index, line)| {
            if let Some(lang) = language.map(str::trim).filter(|s| !s.is_empty()) {
                let mut texts = HashMap::new();
                texts.insert(lang.to_owned(), line.to_owned());
                SubtitleEntryDto {
                    id: format!("subtitle_{:07}", index + 1),
                    text: String::new(),
                    texts,
                }
            } else {
                SubtitleEntryDto {
                    id: format!("subtitle_{:07}", index + 1),
                    text: line.to_owned(),
                    texts: HashMap::new(),
                }
            }
        })
        .collect()
}
