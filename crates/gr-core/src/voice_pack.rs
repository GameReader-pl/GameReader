use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{
    EmbeddedPlugin, ManifestRequirement, Name, Preset, TtsEngine, Version, VoicePackId,
    VoicePackSettings,
};

/// Rows persisted before `manifest_id` existed carry the field as an
/// explicit JSON `null`, not a missing key — `#[serde(default)]` alone only
/// covers the missing-key case, so a present `null` still has to be handled
/// here.
fn deserialize_manifest_id<'de, D>(deserializer: D) -> Result<uuid::Uuid, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<uuid::Uuid>::deserialize(deserializer)?.unwrap_or_default())
}

/// A self-containing voice pack. Beyond audio + subtitles, a pack embeds **at
/// least one** capability populated once at install: an OCR [`Preset`] and/or a
/// HOOK [`EmbeddedPlugin`]. Session start refreshes the preset and settings from the
/// installed ZIP and uses the plugin metadata from this row.
///
/// Pack-authored runtime overrides live on [`VoicePackSettings`] (read from
/// `settings.json` at install and persisted alongside the row). The
/// `description`, `locale`, and `requirements` mirrors are copied from the
/// manifest so the pack details page can render them for installed packs the
/// same way it does for catalog entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct VoicePack {
    /// Install identifier (UUID), minted fresh at every install.
    pub id: VoicePackId,
    /// The pack author's stable `manifest.json` `id`, copied at install.
    /// Unlike [`Self::id`] this does not change on reinstall or a
    /// republished update, so it is the key used for
    /// [`crate::PackIdentity`] / [`crate::PackOverrides`]. `Uuid::nil()` on
    /// rows persisted before this field existed; those heal to a real value
    /// on next reinstall.
    #[specta(type = Option<uuid::Uuid>)]
    #[serde(default, deserialize_with = "deserialize_manifest_id")]
    pub manifest_id: uuid::Uuid,
    /// Human-readable pack name.
    pub name: Name,
    /// Pack semantic version.
    pub version: Version,
    /// Author handle or display name.
    pub author: String,
    /// TTS provider that authored the pack.
    pub tts_engine: TtsEngine,
    /// On-disk size of the pack zip in bytes. Stored as `u64` to support
    /// multi-GB packs; serialized as `u32` (clamped at `u32::MAX`) to stay
    /// inside JS's safe-integer range on the Tauri boundary.
    #[specta(type = u32)]
    #[serde(
        serialize_with = "crate::serde_helpers::serialize_u64_as_u32",
        deserialize_with = "crate::serde_helpers::deserialize_u32_as_u64"
    )]
    pub zip_size_bytes: u64,
    /// blake3 hash of the zip payload. Used as the dedup key
    /// (re-imports of the same content are rejected).
    pub checksum: String,
    /// On-disk location of the `.zip`, relative to the app data dir
    /// (e.g. `library/<repo>/voice-packs/<entry>/pack.zip`, or the legacy
    /// `voice-packs/<id>.zip`). The runtime loader resolves it against the data dir.
    pub file_path: String,
    /// Pack-authored runtime overrides (`settings.json`). `None` when the pack
    /// shipped without a `settings.json` (or with one whose body validated to
    /// empty).
    #[serde(default)]
    pub settings: Option<VoicePackSettings>,
    /// Embedded OCR preset body, read from the pack's `preset.json` at install.
    /// `Some` enables the OCR source for this pack.
    #[serde(default)]
    pub preset: Option<Preset>,
    /// Embedded HOOK plugin, extracted from the pack's root `plugin.dll` at
    /// install. `Some` enables the HOOK source for this pack.
    #[serde(default)]
    pub plugin: Option<EmbeddedPlugin>,
    /// App-data-relative path of the extracted cover image (`images/cover.jpg`),
    /// when the pack embedded one. Served for the installed card/detail.
    #[serde(default)]
    pub cover_path: Option<String>,
    /// Pack description copied from `manifest.json`. Drives the installed-pack
    /// details hero (catalog entries carry the same string via
    /// [`crate::VoicePackEntry::meta`]).
    #[serde(default)]
    pub description: Option<String>,
    /// Locale hint copied from `manifest.json`.
    #[serde(default)]
    pub locale: Option<String>,
    /// Optional TTS voice identifier (e.g. ElevenLabs voice id) copied from
    /// `manifest.json`. Surfaced on the pack details hero as a badge.
    #[serde(default)]
    pub tts_voice: Option<String>,
    /// External prerequisites copied from `manifest.json`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<ManifestRequirement>,
    /// Subtitle language selected for this session, e.g. "pl" or "en".
    /// `None` uses the legacy/default `text` field. Populated by the UI when
    /// the pack has `text_<lang>` variants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_language: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::VoicePack;
    use crate::serde_helpers::serialize_u64_as_u32 as serialize_zip_size;
    use crate::{Name, TtsEngine, Version, VoicePackId};

    fn sample_pack(zip_size_bytes: u64) -> VoicePack {
        VoicePack {
            id: VoicePackId::new(),
            manifest_id: *VoicePackId::new().as_uuid(),
            name: Name::new("Test Pack".to_string()),
            version: Version::parse("1.0.0").unwrap(),
            author: "tester".to_string(),
            tts_engine: TtsEngine::new("dummy".to_string()),
            zip_size_bytes,
            checksum: "deadbeef".to_string(),
            file_path: "voice-packs/test.zip".to_string(),
            settings: None,
            preset: None,
            plugin: None,
            cover_path: None,
            description: None,
            locale: None,
            tts_voice: None,
            requirements: vec![],
            subtitle_language: None,
        }
    }

    #[test]
    fn json_roundtrip_preserves_in_range_zip_size() {
        let pack = sample_pack(1_234_567_890);
        let json = serde_json::to_string(&pack).unwrap();
        let back: VoicePack = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pack);
        assert_eq!(back.zip_size_bytes, 1_234_567_890);
    }

    #[test]
    fn json_clamps_zip_size_above_u32_max() {
        let ten_gb: u64 = 10 * 1024 * 1024 * 1024;
        let pack = sample_pack(ten_gb);
        let value = serde_json::to_value(&pack).unwrap();
        let serialized = value.get("zip_size_bytes").unwrap();
        assert_eq!(serialized, u32::MAX);
        assert_eq!(serialized, 4_294_967_295u64);
    }

    #[test]
    fn json_accepts_u32_from_frontend_and_widens_to_u64() {
        let pack = sample_pack(500);
        let json = serde_json::to_string(&pack).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut obj = value.as_object().unwrap().clone();
        obj.insert("zip_size_bytes".to_string(), serde_json::json!(500u32));
        let back: VoicePack = serde_json::from_value(serde_json::Value::Object(obj)).unwrap();
        assert_eq!(back.zip_size_bytes, 500u64);
    }

    #[test]
    fn serializer_clamps_at_u32_max_boundary() {
        let mut s = serde_json::Serializer::new(Vec::new());
        serialize_zip_size(&((u32::MAX as u64) + 1), &mut s).unwrap();
        let bytes = s.into_inner();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v, serde_json::json!(u32::MAX));
    }

    #[test]
    fn serializer_passes_through_in_range_value() {
        let mut s = serde_json::Serializer::new(Vec::new());
        serialize_zip_size(&1024, &mut s).unwrap();
        let bytes = s.into_inner();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v, serde_json::json!(1024u32));
    }

    #[test]
    fn deserializer_accepts_u32_max_boundary_value() {
        let json = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "name": "Test Pack",
            "version": "1.0.0",
            "author": "tester",
            "tts_engine": "dummy",
            "zip_size_bytes": u32::MAX,
            "checksum": "deadbeef",
            "file_path": "voice-packs/test.zip",
        });
        let pack: VoicePack = serde_json::from_value(json).unwrap();
        assert_eq!(pack.zip_size_bytes, u32::MAX as u64);
        assert_eq!(pack.description, None);
        assert_eq!(pack.locale, None);
        assert!(pack.requirements.is_empty());
        assert_eq!(pack.settings, None);
    }

    #[test]
    fn deserializer_saturates_legacy_row_above_u32_max() {
        // Rows persisted during the plain-`u64` era (32bca42..dbb6ee4) can
        // carry a value above `u32::MAX` for a multi-GiB pack; this must not
        // hard-error the whole row, mirroring the serializer's saturation.
        let ten_gb: u64 = 10 * 1024 * 1024 * 1024;
        let json = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "name": "Huge Pack",
            "version": "1.0.0",
            "author": "tester",
            "tts_engine": "dummy",
            "zip_size_bytes": ten_gb,
            "checksum": "deadbeef",
            "file_path": "voice-packs/huge.zip",
        });
        let pack: VoicePack = serde_json::from_value(json).unwrap();
        assert_eq!(pack.zip_size_bytes, u32::MAX as u64);
    }

    #[test]
    fn legacy_pack_json_without_settings_or_manifest_fields_deserializes() {
        let json = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "name": "Legacy Pack",
            "version": "1.0.0",
            "author": "tester",
            "tts_engine": "dummy",
            "zip_size_bytes": 1024,
            "checksum": "deadbeef",
            "file_path": "voice-packs/legacy.zip"
        });
        let pack: VoicePack = serde_json::from_value(json).unwrap();
        assert_eq!(pack.settings, None);
        assert_eq!(pack.description, None);
        assert_eq!(pack.locale, None);
        assert!(pack.requirements.is_empty());
    }

    #[test]
    fn explicit_null_manifest_id_heals_to_nil() {
        // A legacy row projected before `manifest_id` existed carries the
        // field as an explicit `null`, not a missing key — this must not
        // error.
        let json = serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "manifest_id": null,
            "name": "Legacy Pack",
            "version": "1.0.0",
            "author": "tester",
            "tts_engine": "dummy",
            "zip_size_bytes": 1024,
            "checksum": "deadbeef",
            "file_path": "voice-packs/legacy.zip"
        });
        let pack: VoicePack = serde_json::from_value(json).unwrap();
        assert!(pack.manifest_id.is_nil());
    }
}
