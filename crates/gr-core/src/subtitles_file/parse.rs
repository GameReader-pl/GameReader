use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;

use super::{default_language, SubtitleEntry, SubtitleId, SubtitlesError, SubtitlesFile};

#[derive(Debug, Deserialize)]
struct RawSubtitles {
    #[serde(default)]
    entries: Vec<RawEntry>,
}

#[derive(Debug, Deserialize)]
struct RawEntry {
    id: String,
    #[serde(default)]
    text: String,
    #[serde(flatten)]
    extra: HashMap<String, String>,
}

/// Collect every `text_<locale>` key from a raw entry into a locale map.
fn collect_texts(extra: HashMap<String, String>) -> HashMap<String, String> {
    let mut texts = HashMap::new();
    for (key, value) in extra {
        let Some(lang) = key.strip_prefix("text_") else {
            continue;
        };
        let lang = lang.to_ascii_lowercase();
        if !lang.is_empty() {
            texts.insert(lang, value);
        }
    }
    texts
}

impl SubtitlesFile {
    /// Parses the `subtitles.json` document: `{ "entries": [ { "id", "text" }, ... ] }`.
    /// Extra top-level fields (e.g. `schema_version`) are ignored.
    pub fn parse(value: Value) -> Result<Self, SubtitlesError> {
        let raw: RawSubtitles = serde_json::from_value(value).map_err(|e| SubtitlesError {
            reason: e.to_string(),
        })?;
        Ok(Self::from_entries(Self::parse_entries(raw)?))
    }

    /// Streams a subtitle document into the runtime index. Buffer file readers
    /// to avoid a system call per byte.
    pub fn from_reader(reader: impl Read) -> Result<Self, SubtitlesError> {
        let (entries, normalized) = Self::read_index_parts(reader, None)?;
        Ok(Self::from_indexed(entries, normalized))
    }

    /// Parse and normalize one language for sidecar creation without building
    /// a runtime search index. The vectors retain the source document's order.
    pub fn read_index_parts(
        reader: impl Read,
        language: Option<&str>,
    ) -> Result<(Vec<SubtitleEntry>, Vec<String>), SubtitlesError> {
        let raw: RawSubtitles = serde_json::from_reader(reader).map_err(|e| SubtitlesError {
            reason: e.to_string(),
        })?;
        Ok(Self::normalized_parts(Self::parse_entries(raw)?, language))
    }

    fn parse_entries(raw: RawSubtitles) -> Result<Vec<SubtitleEntry>, SubtitlesError> {
        let mut entries = Vec::with_capacity(raw.entries.len());
        for (index, entry) in raw.entries.into_iter().enumerate() {
            if entry.id.is_empty() {
                return Err(SubtitlesError {
                    reason: format!("entry at index {index} has an empty id"),
                });
            }
            let texts = collect_texts(entry.extra);
            // Legacy entries use `text` as the only/fallback value. New-style
            // entries may leave `text` empty when every language is explicit;
            // in that case, fall back to the preferred variant. `HashMap`
            // iteration order is random, so picking "the first" one made the
            // fallback language change from load to load.
            let text = if entry.text.is_empty() {
                let languages: Vec<String> = texts.keys().cloned().collect();
                default_language(&languages)
                    .and_then(|language| texts.get(&language).cloned())
                    .ok_or_else(|| SubtitlesError {
                        reason: format!("entry at index {index} has no text"),
                    })?
            } else {
                entry.text
            };
            let mut texts: Vec<_> = texts.into_iter().collect();
            texts.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            entries.push(SubtitleEntry {
                id: SubtitleId::new(entry.id),
                text,
                texts: texts.into_boxed_slice(),
            });
        }

        Ok(entries)
    }
}
