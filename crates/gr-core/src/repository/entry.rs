use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use crate::manifest_requirement::ManifestRequirement;
use crate::repository::repository_error::RepositoryError;
use crate::{Name, TtsEngine, Version};

/// Major version of the index `schema_version` this build understands.
/// Fetchers accept any `1.x` major, so additive fields (new `Option<T>` /
/// `#[serde(default)]` members on [`VoicePackEntry`]) never require a bump.
pub const SUPPORTED_SCHEMA_MAJOR: u64 = 1;

/// Fields shared by every catalog entry. Flattened into each entry's JSON
/// representation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct EntryMeta {
    /// Stable UUID for this catalog entry.
    pub id: Uuid,
    /// Display name.
    pub name: Name,
    /// Semantic version.
    pub version: Version,
    /// HTTPS URL the artifact is downloaded from.
    pub download_url: String,
    /// Artifact size in bytes. Stored as `u64` for multi-GB packs but exported
    /// to JS as `u32` (clamped), mirroring `VoicePack::zip_size_bytes`.
    #[specta(type = u32)]
    #[serde(
        serialize_with = "crate::serde_helpers::serialize_u64_as_u32",
        deserialize_with = "crate::serde_helpers::deserialize_u32_as_u64"
    )]
    pub file_size_bytes: u64,
    /// blake3 hex digest of the downloadable artifact.
    pub checksum: String,
    /// Human-readable description.
    #[serde(default)]
    pub description: Option<String>,
    /// RFC3339 publish timestamp, when the repository advertises it.
    #[serde(default)]
    pub published_at: Option<String>,
    /// Minimum app version required to install this entry.
    #[serde(default)]
    pub min_app_version: Option<Version>,
}

/// A voice-pack catalog entry. A pack is self-containing: `has_preset` /
/// `has_plugin` advertise its embedded OCR/HOOK capabilities before download,
/// and `cover_url` provides pre-install browse art. Every catalog entry must
/// advertise a cover — there is no fallback placeholder on the browse grid.
///
/// Index `schema_version`: `1.0.0`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct VoicePackEntry {
    /// Shared entry fields (`id`, `name`, `version`, …).
    #[serde(flatten)]
    pub meta: EntryMeta,
    /// TTS provider that authored the pack.
    pub tts_engine: TtsEngine,
    /// Author handle / display name.
    #[serde(default)]
    pub author: Option<String>,
    /// Locale hint (BCP-47).
    #[serde(default)]
    pub locale: Option<String>,
    /// Optional TTS voice identifier (e.g. ElevenLabs voice id).
    #[serde(default)]
    pub tts_voice: Option<String>,
    /// The pack embeds an OCR preset.
    #[serde(default)]
    pub has_preset: bool,
    /// The pack embeds a HOOK plugin.
    #[serde(default)]
    pub has_plugin: bool,
    /// Pre-install browse cover art URL. Required — a catalog entry without
    /// one is rejected by the authoring tools (`buildEntry` / the index
    /// generator) before it is ever published.
    pub cover_url: String,
    /// External prerequisites copied from the pack manifest by the author
    /// wizard. Surfaced on the pack details page before install.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<ManifestRequirement>,
}

fn ensure_schema_major(version: &str) -> Result<(), RepositoryError> {
    let major = version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u64>().ok())
        .ok_or_else(|| RepositoryError::UnsupportedSchemaVersion {
            found: version.to_owned(),
        })?;
    if major == SUPPORTED_SCHEMA_MAJOR {
        Ok(())
    } else {
        Err(RepositoryError::UnsupportedSchemaVersion {
            found: version.to_owned(),
        })
    }
}

/// Deserialization target for an index file: `{ schema_version, generated_at?, entries }`.
#[derive(Debug, Clone, Deserialize)]
pub struct CatalogIndex<T> {
    /// `schema_version` string (`"MAJOR.MINOR.PATCH"`).
    pub schema_version: String,
    /// Optional RFC3339 timestamp the index was generated.
    #[serde(default)]
    pub generated_at: Option<String>,
    /// Index entries (typed by `T`).
    #[serde(default = "Vec::new")]
    pub entries: Vec<T>,
}

impl<T> CatalogIndex<T> {
    /// Ensures the index major version is compatible with this build.
    pub fn ensure_compatible(&self) -> Result<(), RepositoryError> {
        ensure_schema_major(&self.schema_version)
    }
}

/// Deserialization target for a repository's single root `index.json`:
/// `{ schema_version, generated_at?, voice_packs? }`. A missing `voice_packs`
/// section deserializes to an empty `Vec`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RootIndex {
    /// `schema_version` string (`"MAJOR.MINOR.PATCH"`).
    pub schema_version: String,
    /// Optional RFC3339 timestamp the index was generated.
    #[serde(default)]
    pub generated_at: Option<String>,
    /// Voice-pack entries in this repository.
    #[serde(default = "Vec::new")]
    pub voice_packs: Vec<VoicePackEntry>,
}

impl RootIndex {
    /// Ensures the root index major version is compatible with this build.
    pub fn ensure_compatible(&self) -> Result<(), RepositoryError> {
        ensure_schema_major(&self.schema_version)
    }

    /// Moves the parsed root index into a [`RepositoryCatalog`].
    pub fn into_catalog(self) -> RepositoryCatalog {
        RepositoryCatalog {
            voice_packs: self.voice_packs,
        }
    }
}

/// The full set of entries a repository advertises.
#[derive(Debug, Clone, Default)]
pub struct RepositoryCatalog {
    /// Voice-pack entries in the repository.
    pub voice_packs: Vec<VoicePackEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_voice_pack_entry_with_flattened_meta() {
        let json = serde_json::json!({
            "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
            "name": "RDR2 Polski Lektor",
            "version": "1.0.0",
            "tts_engine": "ElevenLabs",
            "download_url": "https://s3.example.com/pack.zip",
            "file_size_bytes": 1234,
            "checksum": "deadbeef",
            "locale": "pl-PL",
            "has_preset": true,
            "has_plugin": false,
            "cover_url": "https://example.com/cover.jpg"
        });
        let entry: VoicePackEntry = serde_json::from_value(json).unwrap();
        assert_eq!(entry.meta.name.as_str(), "RDR2 Polski Lektor");
        assert_eq!(entry.tts_engine.as_str(), "ElevenLabs");
        assert_eq!(entry.locale.as_deref(), Some("pl-PL"));
        assert_eq!(entry.author, None);
        assert!(entry.has_preset);
        assert!(!entry.has_plugin);
        assert!(entry.requirements.is_empty());
    }

    #[test]
    fn deserializes_voice_pack_entry_with_requirements() {
        let json = serde_json::json!({
            "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
            "name": "RDR2 Polski Lektor",
            "version": "1.0.0",
            "tts_engine": "ElevenLabs",
            "download_url": "https://s3.example.com/pack.zip",
            "file_size_bytes": 1234,
            "checksum": "deadbeef",
            "locale": "pl-PL",
            "has_plugin": true,
            "cover_url": "https://example.com/cover.jpg",
            "requirements": [{
                "name": "Spolszczenie RDR2",
                "description": "Zainstaluj paczkę spolszczenia przed uruchomieniem.",
                "url": "https://example.com/spolszczenie.zip"
            }]
        });
        let entry: VoicePackEntry = serde_json::from_value(json).unwrap();
        assert_eq!(entry.requirements.len(), 1);
        assert_eq!(entry.requirements[0].name, "Spolszczenie RDR2");
    }

    #[test]
    fn entry_omits_empty_requirements_in_serialized_form() {
        let entry: VoicePackEntry = serde_json::from_value(serde_json::json!({
            "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
            "name": "P", "version": "1.0.0", "tts_engine": "T",
            "download_url": "https://x", "file_size_bytes": 1, "checksum": "c",
            "cover_url": "https://example.com/cover.jpg"
        }))
        .unwrap();
        let json = serde_json::to_value(&entry).unwrap();
        assert!(
            !json.as_object().unwrap().contains_key("requirements"),
            "empty requirements should be skipped"
        );
    }

    #[test]
    fn deserializes_index_envelope() {
        let json = serde_json::json!({
            "schema_version": "1.0.0",
            "entries": []
        });
        let index: CatalogIndex<VoicePackEntry> = serde_json::from_value(json).unwrap();
        assert!(index.ensure_compatible().is_ok());
        assert!(index.entries.is_empty());
    }

    #[test]
    fn rejects_incompatible_major() {
        let index: CatalogIndex<VoicePackEntry> = serde_json::from_value(serde_json::json!({
            "schema_version": "2.0.0",
            "entries": []
        }))
        .unwrap();
        assert!(index.ensure_compatible().is_err());
    }

    #[test]
    fn rejects_unparseable_schema_version() {
        let index: CatalogIndex<VoicePackEntry> = serde_json::from_value(serde_json::json!({
            "schema_version": "not-a-version",
            "entries": []
        }))
        .unwrap();
        assert!(index.ensure_compatible().is_err());
    }

    #[test]
    fn root_index_deserializes_voice_packs() {
        let json = serde_json::json!({
            "schema_version": "1.0.0",
            "generated_at": "2026-07-02T22:10:01Z",
            "voice_packs": [{
                "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
                "name": "RDR2 Polski Lektor",
                "version": "1.0.0",
                "tts_engine": "ElevenLabs",
                "download_url": "https://example.com/pack.zip",
                "file_size_bytes": 1234,
                "checksum": "deadbeef",
                "locale": "pl-PL",
                "has_plugin": true,
                "cover_url": "https://example.com/cover.jpg"
            }]
        });
        let index: RootIndex = serde_json::from_value(json).unwrap();
        assert!(index.ensure_compatible().is_ok());
        assert_eq!(index.voice_packs.len(), 1);
        assert!(index.voice_packs[0].has_plugin);
        assert_eq!(
            index.voice_packs[0].meta.name.as_str(),
            "RDR2 Polski Lektor"
        );
    }

    #[test]
    fn root_index_defaults_missing_section_to_empty() {
        let json = serde_json::json!({
            "schema_version": "1.0.0"
        });
        let index: RootIndex = serde_json::from_value(json).unwrap();
        assert!(index.voice_packs.is_empty());
    }

    #[test]
    fn root_index_rejects_incompatible_major() {
        let index: RootIndex = serde_json::from_value(serde_json::json!({
            "schema_version": "2.0.0",
            "voice_packs": []
        }))
        .unwrap();
        assert!(index.ensure_compatible().is_err());
    }
}
