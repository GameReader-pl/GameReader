use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::manifest_requirement::ManifestRequirement;
use crate::{Name, TtsEngine, Version};

/// Parsed, validated content of a pack's `manifest.json`. Constructed via
/// [`VoicePackManifest::parse`] from a raw [`serde_json::Value`]; the parser
/// is the single authority for which fields are required and how
/// optional fields are normalised (e.g. blank `locale` becomes an error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoicePackManifest {
    /// Human-readable pack name. Must be non-empty (enforced by `parse`).
    pub name: Name,
    /// Semantic version. Must be `MAJOR.MINOR.PATCH[-pre][+build]`.
    pub version: Version,
    /// Pack author handle or display name. Must be non-empty.
    pub author: String,
    /// TTS provider that authored the pack (display hint).
    pub tts_engine: TtsEngine,
    /// Optional TTS voice identifier (e.g. ElevenLabs voice id, Azure voice
    /// name). Author-supplied; the runtime never validates against a TTS
    /// provider catalogue — it's a display hint surfaced on the pack details
    /// page so a user knows which voice the pack was authored against.
    pub tts_voice: Option<String>,
    /// The pack embeds a `preset.json` (enables the OCR source).
    pub has_preset: bool,
    /// The pack embeds a root `plugin.dll` (enables the HOOK source).
    pub has_plugin: bool,
    /// Stable per-pack UUID, generated once by the pack author wizard and
    /// persisted in `manifest.json`. The catalog install key is
    /// `<repository>:<id>`, so it stays stable across republishes.
    pub id: Uuid,
    /// Required locale hint (BCP-47, e.g. `pl-PL`). Always normalised to a
    /// non-empty `Some` by [`VoicePackManifest::parse`]; the wizard prefills
    /// `"pl-PL"` so an unpackaged pack is never regionless.
    pub locale: Option<String>,
    /// Human-readable description used in the catalog and the pack details page.
    pub description: Option<String>,
    /// External prerequisites (e.g. a Polish localization mod the pack depends
    /// on). Empty strings in `name`/`description` and non-`https://` URLs are
    /// rejected by `parse`.
    pub requirements: Vec<ManifestRequirement>,
}

/// Error returned by [`VoicePackManifest::parse`] when a manifest field fails
/// validation. Points at the offending `field` name with a human-readable
/// `reason`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    field: &'static str,
    reason: String,
}

impl ManifestError {
    /// Returns the manifest field name that failed validation.
    pub fn field(&self) -> &'static str {
        self.field
    }
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid manifest field `{}`: {}",
            self.field, self.reason
        )
    }
}

impl std::error::Error for ManifestError {}

#[derive(Debug, Deserialize, Serialize)]
struct RawManifest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    tts_engine: Option<String>,
    #[serde(default)]
    tts_voice: Option<String>,
    #[serde(default)]
    has_preset: bool,
    #[serde(default)]
    has_plugin: bool,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    locale: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    requirements: Vec<RawRequirement>,
}

#[derive(Debug, Deserialize, Serialize)]
struct RawRequirement {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value.and_then(|s| {
        let trimmed = s.trim().to_owned();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn validate_requirement(
    raw: RawRequirement,
    index: usize,
) -> Result<ManifestRequirement, ManifestError> {
    let name = raw.name.ok_or_else(|| ManifestError {
        field: "requirements",
        reason: format!("[{index}] missing `name`"),
    })?;
    if name.trim().is_empty() {
        return Err(ManifestError {
            field: "requirements",
            reason: format!("[{index}] `name` must be non-empty"),
        });
    }
    let description = raw.description.ok_or_else(|| ManifestError {
        field: "requirements",
        reason: format!("[{index}] missing `description`"),
    })?;
    if description.trim().is_empty() {
        return Err(ManifestError {
            field: "requirements",
            reason: format!("[{index}] `description` must be non-empty"),
        });
    }
    let url = crate::manifest_requirement::normalize_https_url(raw.url.as_deref()).map_err(
        |crate::manifest_requirement::NotHttpsUrl| ManifestError {
            field: "requirements",
            reason: format!("[{index}] `url` must use https:// scheme"),
        },
    )?;
    Ok(ManifestRequirement {
        name: name.trim().to_owned(),
        description: description.trim().to_owned(),
        url,
    })
}

impl VoicePackManifest {
    /// Parses and validates a raw [`serde_json::Value`] as a [`VoicePackManifest`].
    /// Required fields: `id` (UUID), `name`, `version` (semver), `author`,
    /// `tts_engine`, `locale` (BCP-47, non-blank). Optional fields are
    /// normalised (blank strings become `None`) and each requirement entry
    /// must have non-empty `name`/`description` and an `https://` URL when
    /// present.
    pub fn parse(value: Value) -> Result<Self, ManifestError> {
        let raw: RawManifest =
            serde_json::from_value(value).map_err(|e: serde_json::Error| ManifestError {
                field: "<root>",
                reason: e.to_string(),
            })?;

        let name_str = raw.name.ok_or_else(|| ManifestError {
            field: "name",
            reason: "missing".to_owned(),
        })?;
        if name_str.trim().is_empty() {
            return Err(ManifestError {
                field: "name",
                reason: "empty".to_owned(),
            });
        }
        let name = Name::new(name_str.trim().to_owned());

        let version_str = raw.version.ok_or_else(|| ManifestError {
            field: "version",
            reason: "missing".to_owned(),
        })?;
        let version = Version::parse(&version_str).map_err(|e| ManifestError {
            field: "version",
            reason: e.to_string(),
        })?;

        let author = raw.author.ok_or_else(|| ManifestError {
            field: "author",
            reason: "missing".to_owned(),
        })?;
        if author.trim().is_empty() {
            return Err(ManifestError {
                field: "author",
                reason: "empty".to_owned(),
            });
        }
        let author = author.trim().to_owned();

        let tts_engine_str = raw.tts_engine.ok_or_else(|| ManifestError {
            field: "tts_engine",
            reason: "missing".to_owned(),
        })?;
        if tts_engine_str.is_empty() {
            return Err(ManifestError {
                field: "tts_engine",
                reason: "empty".to_owned(),
            });
        }
        let tts_engine = TtsEngine::new(tts_engine_str);

        let id_str = raw.id.ok_or_else(|| ManifestError {
            field: "id",
            reason: "missing".to_owned(),
        })?;
        let id = Uuid::parse_str(&id_str).map_err(|e| ManifestError {
            field: "id",
            reason: format!("invalid UUID: {e}"),
        })?;

        let mut requirements = Vec::with_capacity(raw.requirements.len());
        for (index, raw_req) in raw.requirements.into_iter().enumerate() {
            requirements.push(validate_requirement(raw_req, index)?);
        }

        let locale = normalize_optional_string(raw.locale).ok_or_else(|| ManifestError {
            field: "locale",
            reason: "missing".to_owned(),
        })?;

        Ok(Self {
            name,
            version,
            author,
            tts_engine,
            tts_voice: normalize_optional_string(raw.tts_voice),
            has_preset: raw.has_preset,
            has_plugin: raw.has_plugin,
            id,
            locale: Some(locale),
            description: normalize_optional_string(raw.description),
            requirements,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::VoicePackManifest;

    fn parse(json: Value) -> Result<VoicePackManifest, String> {
        VoicePackManifest::parse(json).map_err(|e| e.to_string())
    }

    fn valid_id() -> &'static str {
        "11111111-2222-3333-4444-555555555555"
    }

    #[test]
    fn parse_accepts_valid_manifest() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "Nazwa Gry",
            "version": "1.0.0",
            "author": "vux",
            "tts_engine": "ElevenLabs",
            "locale": "pl-PL",
            "has_preset": true,
        }))
        .unwrap();
        assert_eq!(m.name.as_str(), "Nazwa Gry");
        assert_eq!(m.version.to_string(), "1.0.0");
        assert_eq!(m.author, "vux");
        assert_eq!(m.tts_engine.as_str(), "ElevenLabs");
        assert_eq!(m.tts_voice, None);
        assert_eq!(m.locale.as_deref(), Some("pl-PL"));
        assert!(m.has_preset);
        assert!(!m.has_plugin);
        assert_eq!(m.id.to_string(), valid_id());
        assert_eq!(m.description, None);
        assert!(m.requirements.is_empty());
    }

    #[test]
    fn parse_defaults_capability_flags_to_false() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n",
            "version": "1.0.0",
            "author": "a",
            "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap();
        assert!(!m.has_preset);
        assert!(!m.has_plugin);
    }

    #[test]
    fn parse_accepts_pre_release_version() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n",
            "version": "1.0.0-rc.1+build.7",
            "author": "a",
            "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap();
        assert_eq!(m.version.to_string(), "1.0.0-rc.1+build.7");
    }

    #[test]
    fn parse_rejects_invalid_version() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("version"), "got: {err}");
    }

    #[test]
    fn parse_rejects_empty_name() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("name"), "got: {err}");
    }

    #[test]
    fn parse_rejects_empty_author() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("author"), "got: {err}");
    }

    #[test]
    fn parse_rejects_empty_tts_engine() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("tts_engine"), "got: {err}");
    }

    #[test]
    fn parse_rejects_missing_locale() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
        }))
        .unwrap_err();
        assert!(err.contains("`locale`"), "got: {err}");
    }

    #[test]
    fn parse_rejects_blank_locale() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "   ",
        }))
        .unwrap_err();
        assert!(err.contains("`locale`"), "got: {err}");
    }

    #[test]
    fn parse_rejects_wrong_field_type() {
        let err = parse(json!({
            "id": valid_id(),
            "name": 123, "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("invalid"), "got: {err}");
    }

    #[test]
    fn parse_rejects_missing_id() {
        let err = parse(json!({
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("`id`"), "expected id in error, got: {err}");
    }

    #[test]
    fn parse_rejects_malformed_id() {
        let err = parse(json!({
            "id": "not-a-uuid",
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap_err();
        assert!(err.contains("`id`"), "got: {err}");
    }

    #[test]
    fn parse_accepts_locale_description_and_tts_voice() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "tts_voice": "Brian",
            "description": "Pakiet lektora"
        }))
        .unwrap();
        assert_eq!(m.locale.as_deref(), Some("pl-PL"));
        assert_eq!(m.tts_voice.as_deref(), Some("Brian"));
        assert_eq!(m.description.as_deref(), Some("Pakiet lektora"));
    }

    #[test]
    fn parse_normalizes_blank_description_to_none() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "tts_voice": "  ",
            "description": ""
        }))
        .unwrap();
        assert_eq!(m.tts_voice, None);
        assert_eq!(m.description, None);
    }

    #[test]
    fn parse_accepts_missing_tts_voice() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL"
        }))
        .unwrap();
        assert_eq!(m.tts_voice, None);
    }

    #[test]
    fn parse_accepts_requirements_list() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "requirements": [
                {
                    "name": "Spolszczenie RDR2",
                    "description": "Zainstaluj paczkę spolszczenia",
                    "url": "https://example.com/spolszczenie.zip"
                },
                {
                    "name": "Mod X",
                    "description": "Zainstaluj mod X przed uruchomieniem"
                }
            ]
        }))
        .unwrap();
        assert_eq!(m.requirements.len(), 2);
        assert_eq!(m.requirements[0].name, "Spolszczenie RDR2");
        assert_eq!(
            m.requirements[0].url.as_deref(),
            Some("https://example.com/spolszczenie.zip")
        );
        assert_eq!(m.requirements[1].url, None);
    }

    #[test]
    fn parse_rejects_requirement_with_empty_name() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "requirements": [{"name": "  ", "description": "d"}]
        }))
        .unwrap_err();
        assert!(err.contains("requirements"), "got: {err}");
    }

    #[test]
    fn parse_rejects_requirement_with_empty_description() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "requirements": [{"name": "n", "description": ""}]
        }))
        .unwrap_err();
        assert!(err.contains("requirements"), "got: {err}");
    }

    #[test]
    fn parse_rejects_requirement_with_non_https_url() {
        let err = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "requirements": [{
                "name": "n",
                "description": "d",
                "url": "http://example.com/x.zip"
            }]
        }))
        .unwrap_err();
        assert!(err.contains("requirements"), "got: {err}");
        assert!(
            err.contains("https://") || err.contains("https"),
            "expected https guidance in error, got: {err}"
        );
    }

    #[test]
    fn parse_treats_missing_requirements_as_empty_vec() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
        }))
        .unwrap();
        assert!(m.requirements.is_empty());
    }

    #[test]
    fn parse_accepts_requirement_with_blank_url_as_none() {
        let m = parse(json!({
            "id": valid_id(),
            "name": "n", "version": "1.0.0", "author": "a", "tts_engine": "e",
            "locale": "pl-PL",
            "requirements": [{"name": "n", "description": "d", "url": ""}]
        }))
        .unwrap();
        assert_eq!(m.requirements[0].url, None);
    }
}
