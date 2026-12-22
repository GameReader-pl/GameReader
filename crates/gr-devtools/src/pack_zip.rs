//! Inspects an already-built pack `.zip` to derive the data an `index.json`
//! entry needs — reads `manifest.json`, sniffs preset/plugin/cover presence,
//! and blake3-hashes the whole archive (the archive itself is the
//! distributable artifact, so its hash/size are what `checksum` /
//! `file_size_bytes` must reflect).
//!
//! The only consumer is the `Generator indeksu` developer page
//! (`src/routes/developer/index-generator`), reached through the
//! `summarize_pack_zip_file` command in
//! `crates/gr-tauri/src/commands/index_generator.rs`. Frontend `buildEntry`
//! (`src/lib/utils/index-entry.ts`) combines [`PackZipSummary`] with the
//! distribution-only fields that don't live in the pack itself
//! (`download_url`, `cover_url`, `published_at`, `min_app_version`).

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use blake3::Hasher;
use gr_core::{VoicePackManifest, COVER_CANDIDATES, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::pack_validate::ManifestSummary;

/// Buffer size used while hashing the zip. 1 MiB amortises the per-chunk
/// `blake3::Hasher::update` overhead while staying friendly on
/// memory-constrained machines for multi-GB packs.
const HASH_BUF: usize = 1 << 20;

/// Result of [`summarize_pack_zip`].
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PackZipSummary {
    /// Parsed `manifest.json` summary, in the same shape the wizard uses to
    /// prefill its forms.
    pub manifest: ManifestSummary,
    /// `preset.json` is present at the zip root.
    pub has_preset: bool,
    /// `plugin.dll` is present at the zip root.
    pub has_plugin: bool,
    /// Cover image entry name inside the zip (e.g. `images/cover.jpg`),
    /// when one of [`COVER_CANDIDATES`] is present.
    pub cover: Option<String>,
    /// blake3 hex digest of the whole zip file, lowercase.
    pub checksum: String,
    /// Zip file size in bytes. Stored as `u64` for multi-GB packs but
    /// exported to JS as `u32` (clamped), mirroring `EntryMeta::file_size_bytes`.
    #[specta(type = u32)]
    #[serde(
        serialize_with = "serialize_artifact_size",
        deserialize_with = "deserialize_artifact_size"
    )]
    pub file_size_bytes: u64,
}

fn serialize_artifact_size<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let clamped = u32::try_from(*value).unwrap_or(u32::MAX);
    serializer.serialize_u32(clamped)
}

fn deserialize_artifact_size<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = u32::deserialize(deserializer)?;
    Ok(u64::from(value))
}

#[derive(Debug)]
pub enum PackZipError {
    Io { path: PathBuf, source: io::Error },
    Zip(String),
    MissingManifest,
    InvalidManifest(String),
}

impl fmt::Display for PackZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackZipError::Io { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            PackZipError::Zip(m) => write!(f, "zip error: {m}"),
            PackZipError::MissingManifest => write!(f, "missing required manifest.json"),
            PackZipError::InvalidManifest(m) => write!(f, "invalid manifest: {m}"),
        }
    }
}

impl std::error::Error for PackZipError {}

impl From<PackZipError> for String {
    fn from(e: PackZipError) -> Self {
        e.to_string()
    }
}

fn io_err(path: &Path, source: io::Error) -> PackZipError {
    PackZipError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Opens `path` as a pack zip, parses its `manifest.json`, sniffs preset /
/// plugin / cover presence, and hashes the whole file. Blocking — call on
/// the Tauri `spawn_blocking` pool.
pub fn summarize_pack_zip(path: &Path) -> Result<PackZipSummary, PackZipError> {
    let manifest = read_manifest(path)?;
    let (has_preset, has_plugin, cover) = sniff_embeds(path)?;
    let (checksum, file_size_bytes) = hash_zip_file(path)?;

    Ok(PackZipSummary {
        manifest: ManifestSummary::from_manifest(&manifest),
        has_preset,
        has_plugin,
        cover,
        checksum,
        file_size_bytes,
    })
}

fn open_archive(path: &Path) -> Result<zip::ZipArchive<File>, PackZipError> {
    let file = File::open(path).map_err(|e| io_err(path, e))?;
    zip::ZipArchive::new(file).map_err(|e| PackZipError::Zip(e.to_string()))
}

fn read_manifest(path: &Path) -> Result<VoicePackManifest, PackZipError> {
    let mut archive = open_archive(path)?;
    let mut entry = archive
        .by_name(MANIFEST_ENTRY)
        .map_err(|_| PackZipError::MissingManifest)?;
    let mut buf = String::new();
    entry
        .read_to_string(&mut buf)
        .map_err(|e| PackZipError::InvalidManifest(e.to_string()))?;
    drop(entry);

    let value: serde_json::Value =
        serde_json::from_str(&buf).map_err(|e| PackZipError::InvalidManifest(e.to_string()))?;
    VoicePackManifest::parse(value).map_err(|e| PackZipError::InvalidManifest(e.to_string()))
}

fn sniff_embeds(path: &Path) -> Result<(bool, bool, Option<String>), PackZipError> {
    let mut archive = open_archive(path)?;
    let has_preset = archive.by_name(PRESET_ENTRY).is_ok();
    let has_plugin = archive.by_name(PLUGIN_ENTRY).is_ok();
    let cover = COVER_CANDIDATES
        .iter()
        .find(|candidate| archive.by_name(candidate).is_ok())
        .map(|candidate| candidate.to_string());
    Ok((has_preset, has_plugin, cover))
}

/// Streams `path` through a blake3 hasher in fixed-size chunks so multi-GB
/// zips never need to be loaded into memory.
fn hash_zip_file(path: &Path) -> Result<(String, u64), PackZipError> {
    let file = File::open(path).map_err(|e| io_err(path, e))?;
    let file_size = file.metadata().map_err(|e| io_err(path, e))?.len();
    let mut reader = BufReader::with_capacity(HASH_BUF, file);
    let mut hasher = Hasher::new();
    let mut buf = vec![0u8; HASH_BUF];
    loop {
        let read = reader.read(&mut buf).map_err(|e| io_err(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok((hasher.finalize().to_hex().to_string(), file_size))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use gr_core::{MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    use super::*;

    /// Builds a zip at `path` with exactly `entries` (name, bytes) — no
    /// pack-layout validation, so tests can construct exactly the shapes
    /// [`summarize_pack_zip`]'s error branches need (missing manifest,
    /// malformed manifest text, ...) without going through the builder.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for entry in entries {
            let (name, bytes): (&str, &[u8]) = *entry;
            writer.start_file(name, opts).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    fn minimal_manifest() -> &'static [u8] {
        br#"{"id":"11111111-2222-4333-8444-555555555555","name":"Test","version":"1.0.0","author":"tester","tts_engine":"engine","locale":"pl-PL"}"#
    }

    #[test]
    fn summarize_reads_manifest_preset_and_cover_and_hashes_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        write_zip(
            &zip_path,
            &[
                (MANIFEST_ENTRY, minimal_manifest()),
                (PRESET_ENTRY, b"{}"),
                ("images/cover.jpg", b"fake jpg bytes"),
            ],
        );

        let summary = summarize_pack_zip(&zip_path).unwrap();
        assert_eq!(summary.manifest.name, "Test");
        assert_eq!(summary.manifest.version, "1.0.0");
        assert!(summary.has_preset);
        assert!(!summary.has_plugin);
        assert_eq!(summary.cover.as_deref(), Some("images/cover.jpg"));

        let bytes = fs::read(&zip_path).unwrap();
        assert_eq!(summary.file_size_bytes as usize, bytes.len());
        assert_eq!(summary.checksum, blake3::hash(&bytes).to_hex().to_string());
    }

    #[test]
    fn summarize_reports_plugin_and_no_cover_when_only_plugin_present() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        write_zip(
            &zip_path,
            &[
                (MANIFEST_ENTRY, minimal_manifest()),
                (PLUGIN_ENTRY, b"dll bytes"),
            ],
        );

        let summary = summarize_pack_zip(&zip_path).unwrap();
        assert!(!summary.has_preset);
        assert!(summary.has_plugin);
        assert!(summary.cover.is_none());
    }

    #[test]
    fn missing_manifest_entry_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        write_zip(&zip_path, &[("readme.txt", b"notes")]);

        let error = summarize_pack_zip(&zip_path).unwrap_err();
        assert!(matches!(error, PackZipError::MissingManifest));
        assert_eq!(error.to_string(), "missing required manifest.json");
    }

    #[test]
    fn manifest_entry_with_invalid_json_text_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        write_zip(&zip_path, &[(MANIFEST_ENTRY, b"not json at all")]);

        let error = summarize_pack_zip(&zip_path).unwrap_err();
        assert!(matches!(error, PackZipError::InvalidManifest(_)));
        assert!(error.to_string().starts_with("invalid manifest:"));
    }

    #[test]
    fn manifest_missing_required_field_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        // Valid JSON, but VoicePackManifest::parse requires more than a name.
        write_zip(&zip_path, &[(MANIFEST_ENTRY, br#"{"name":"Test"}"#)]);

        let error = summarize_pack_zip(&zip_path).unwrap_err();
        assert!(matches!(error, PackZipError::InvalidManifest(_)));
    }

    #[test]
    fn nonexistent_zip_path_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.zip");
        let error = summarize_pack_zip(&missing).unwrap_err();
        assert!(matches!(error, PackZipError::Io { .. }));
        assert!(error.to_string().contains("I/O error at"));
    }

    #[test]
    fn not_a_zip_file_is_a_zip_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not_a_zip.zip");
        fs::write(&path, b"plain text, not a zip archive at all").unwrap();

        let error = summarize_pack_zip(&path).unwrap_err();
        assert!(matches!(error, PackZipError::Zip(_)));
        assert!(error.to_string().starts_with("zip error:"));
    }

    #[test]
    fn error_variants_convert_into_string() {
        let err: String = PackZipError::MissingManifest.into();
        assert_eq!(err, "missing required manifest.json");
        let err: String = PackZipError::Zip("boom".to_owned()).into();
        assert_eq!(err, "zip error: boom");
    }

    #[test]
    fn file_size_bytes_serde_clamps_to_u32() {
        let mut buf = Vec::new();
        {
            let mut ser = serde_json::Serializer::new(&mut buf);
            serialize_artifact_size(&u64::MAX, &mut ser).unwrap();
        }
        assert_eq!(String::from_utf8(buf).unwrap(), u32::MAX.to_string());

        let mut de = serde_json::Deserializer::from_str("123");
        let value = deserialize_artifact_size(&mut de).unwrap();
        assert_eq!(value, 123u64);
    }
}
