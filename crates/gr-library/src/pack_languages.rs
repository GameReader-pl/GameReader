//! Subtitle languages a voice pack offers, cached beside its `.zip`.
//!
//! Session setup asks for the list every time a pack is selected. Answering it
//! from the archive means parsing the zip's central directory (one record per
//! clip, tens of thousands in a large pack) and the whole `subtitles.json` —
//! seconds on a big pack, on every app start. The answer only changes when the
//! zip does, so it is persisted to `subtitles.languages.json` next to the zip,
//! keyed by the zip's size and modification time, and built eagerly at import.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use gr_core::SessionError;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

const CACHE_FILE: &str = "subtitles.languages.json";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct LanguageCache {
    zip_size: u64,
    zip_modified_nanos: u128,
    languages: Vec<String>,
}

/// The pack's subtitle languages, the preferred one (`pl`, then `en`) first and
/// the rest sorted. Empty for a single-language (`text`-only) pack.
///
/// Reads the cache beside the zip when it still describes the zip, otherwise
/// scans the archive and rewrites the cache (best-effort).
pub fn pack_languages(zip_path: &Path) -> Result<Vec<String>, SessionError> {
    let (zip_size, zip_modified_nanos) = zip_identity(zip_path)?;
    let cache_path = cache_path_for_zip(zip_path);
    if let Some(cache) = read_cache(&cache_path) {
        if cache.zip_size == zip_size && cache.zip_modified_nanos == zip_modified_nanos {
            return Ok(cache.languages);
        }
    }
    let languages = scan_languages(zip_path)?;
    let cache = LanguageCache {
        zip_size,
        zip_modified_nanos,
        languages,
    };
    if let Err(e) = write_cache(&cache_path, &cache) {
        tracing::warn!(error = %e, path = %cache_path.display(), "failed to persist pack languages");
    }
    Ok(cache.languages)
}

fn cache_path_for_zip(zip_path: &Path) -> PathBuf {
    zip_path
        .parent()
        .expect("zip path has a parent directory")
        .join(CACHE_FILE)
}

fn zip_identity(zip_path: &Path) -> Result<(u64, u128), SessionError> {
    let meta = fs::metadata(zip_path)
        .map_err(|e| SessionError::Load(format!("{}: {e}", zip_path.display())))?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    Ok((meta.len(), modified))
}

fn read_cache(path: &Path) -> Option<LanguageCache> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_cache(path: &Path, cache: &LanguageCache) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(cache).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn scan_languages(zip_path: &Path) -> Result<Vec<String>, SessionError> {
    let file = File::open(zip_path)
        .map_err(|e| SessionError::Load(format!("{}: {e}", zip_path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| SessionError::Load(format!("{}: {e}", zip_path.display())))?;
    let entry = archive
        .by_name("subtitles.json")
        .map_err(|_| SessionError::Load("archive is missing subtitles.json".to_owned()))?;
    let document: LanguageScan = serde_json::from_reader(BufReader::new(entry))
        .map_err(|e| SessionError::Load(format!("subtitles.json: {e}")))?;
    Ok(order_languages(document.entries.0))
}

/// Preferred language first (see [`gr_core::default_language`]), the rest in
/// alphabetical order.
fn order_languages(languages: BTreeSet<String>) -> Vec<String> {
    let mut languages: Vec<String> = languages.into_iter().collect();
    if let Some(default) = gr_core::default_language(&languages) {
        if let Some(position) = languages.iter().position(|l| *l == default) {
            let preferred = languages.remove(position);
            languages.insert(0, preferred);
        }
    }
    languages
}

/// Only the `entries` of `subtitles.json`, reduced to the locale suffixes of
/// their `text_<locale>` keys. No text is kept and no matching index is built.
#[derive(Deserialize)]
struct LanguageScan {
    #[serde(default)]
    entries: EntryLanguages,
}

#[derive(Default)]
struct EntryLanguages(BTreeSet<String>);

impl<'de> Deserialize<'de> for EntryLanguages {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(EntriesVisitor)
    }
}

struct EntriesVisitor;

impl<'de> Visitor<'de> for EntriesVisitor {
    type Value = EntryLanguages;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of subtitle entries")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut languages = BTreeSet::new();
        while seq.next_element_seed(EntryKeys(&mut languages))?.is_some() {}
        Ok(EntryLanguages(languages))
    }
}

struct EntryKeys<'a>(&'a mut BTreeSet<String>);

impl<'de> de::DeserializeSeed<'de> for EntryKeys<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for EntryKeys<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a subtitle entry object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            map.next_value::<IgnoredAny>()?;
            if let Some(language) = key.strip_prefix("text_") {
                if !language.is_empty() {
                    self.0.insert(language.to_ascii_lowercase());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn write_pack(dir: &TempDir, subtitles: &str) -> PathBuf {
        let path = dir.path().join("pack.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("subtitles.json", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(subtitles.as_bytes()).unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn lists_locales_with_the_preferred_one_first() {
        let tmp = TempDir::new().unwrap();
        let zip = write_pack(
            &tmp,
            r#"{"schema_version":"1","entries":[
                {"id":"a","text":"x","text_en":"Hi","text_de":"Hallo","text_PL":"Cześć"},
                {"id":"b","text_fr":"Salut","n":[1,{"k":2}]}
            ]}"#,
        );
        assert_eq!(pack_languages(&zip).unwrap(), ["pl", "de", "en", "fr"]);
    }

    #[test]
    fn single_language_pack_has_no_locales() {
        let tmp = TempDir::new().unwrap();
        let zip = write_pack(&tmp, r#"{"entries":[{"id":"a","text":"x"}]}"#);
        assert!(pack_languages(&zip).unwrap().is_empty());
    }

    #[test]
    fn a_matching_cache_answers_without_opening_the_archive() {
        let tmp = TempDir::new().unwrap();
        let zip = write_pack(&tmp, r#"{"entries":[{"id":"a","text_en":"Hi"}]}"#);
        assert_eq!(pack_languages(&zip).unwrap(), ["en"]);
        // Prove the second answer is the cache: a valid cache whose list the
        // archive could never produce is returned as is.
        let cache_path = cache_path_for_zip(&zip);
        let mut cache = read_cache(&cache_path).unwrap();
        cache.languages = vec!["cached".to_owned()];
        write_cache(&cache_path, &cache).unwrap();
        assert_eq!(pack_languages(&zip).unwrap(), ["cached"]);
    }

    #[test]
    fn a_changed_archive_rebuilds_the_cache() {
        let tmp = TempDir::new().unwrap();
        let zip = write_pack(&tmp, r#"{"entries":[{"id":"a","text_en":"Hi"}]}"#);
        assert_eq!(pack_languages(&zip).unwrap(), ["en"]);
        write_pack(
            &tmp,
            r#"{"entries":[{"id":"a","text_en":"Hi","text_pl":"Cześć"}]}"#,
        );
        assert_eq!(pack_languages(&zip).unwrap(), ["pl", "en"]);
    }

    #[test]
    fn a_corrupt_cache_is_rebuilt() {
        let tmp = TempDir::new().unwrap();
        let zip = write_pack(&tmp, r#"{"entries":[{"id":"a","text_en":"Hi"}]}"#);
        fs::write(cache_path_for_zip(&zip), b"not json").unwrap();
        assert_eq!(pack_languages(&zip).unwrap(), ["en"]);
    }
}
