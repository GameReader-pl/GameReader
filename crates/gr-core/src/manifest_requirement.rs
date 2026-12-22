use serde::{Deserialize, Serialize};
use specta::Type;

/// External prerequisite a voice pack depends on (e.g. a Polish localization
/// mod for a game without shipped Polish). Surfaced on the pack details page so
/// a user does not start a session against unrecognised audio. `url`, when
/// present, must be an `https://` link to the external download.
///
/// The `https://` contract is enforced right here in `Deserialize` — not only
/// by `VoicePackManifest::parse`'s import-path validation — because this type
/// is also deserialized directly off an untrusted repository's `index.json`
/// ([`crate::VoicePackEntry::requirements`]), which never goes through the
/// manifest parser. Without it a malicious index could smuggle a `file://`,
/// `steam://`, or `ms-settings:` URI to the frontend's "open external" handler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ManifestRequirement {
    /// Short label of the prerequisite (e.g. "Spolszczenie RDR2").
    pub name: String,
    /// Install-instruction text shown on the pack details page.
    pub description: String,
    /// Optional `https://` link to the external download. A blank string
    /// deserializes to `None`; anything non-blank that isn't `https://` is
    /// rejected at deserialization.
    #[specta(type = Option<String>)]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_https_url"
    )]
    pub url: Option<String>,
}

/// A requirement `url` that is neither blank nor `https://`.
pub(crate) struct NotHttpsUrl;

/// The single definition of the requirement `url` rule: absent or blank means
/// `None`, otherwise the trimmed value must use the `https://` scheme.
///
/// Both entry points into this type share it — [`deserialize_https_url`] below
/// (the untrusted `index.json` path) and `VoicePackManifest::parse`'s
/// `validate_requirement` (the pack-import path) — so the two can never
/// disagree on what a valid requirement URL is. Each maps [`NotHttpsUrl`] to
/// its own error type.
pub(crate) fn normalize_https_url(value: Option<&str>) -> Result<Option<String>, NotHttpsUrl> {
    let Some(trimmed) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.starts_with("https://") {
        Ok(Some(trimmed.to_owned()))
    } else {
        Err(NotHttpsUrl)
    }
}

fn deserialize_https_url<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<String> = Option::deserialize(deserializer)?;
    normalize_https_url(value.as_deref())
        .map_err(|NotHttpsUrl| serde::de::Error::custom("`url` must use the https:// scheme"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_roundtrip_with_url() {
        let r = ManifestRequirement {
            name: "Spolszczenie RDR2".to_owned(),
            description: "Zainstaluj paczkę spolszczenia przed uruchomieniem.".to_owned(),
            url: Some("https://example.com/spolszczenie.zip".to_owned()),
        };
        let json = serde_json::to_string(&r).unwrap();
        let back: ManifestRequirement = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn serde_roundtrip_without_url() {
        let r = ManifestRequirement {
            name: "Mod".to_owned(),
            description: "Zainstaluj mod X".to_owned(),
            url: None,
        };
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("\"url\""), "got: {json}");
        let back: ManifestRequirement = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn deserialize_rejects_non_https_url_even_off_the_catalog_path() {
        // ManifestRequirement is deserialized directly off an untrusted
        // repository's index.json (VoicePackEntry::requirements), which never
        // goes through VoicePackManifest::parse's own https-only check — the
        // enforcement has to live in Deserialize itself.
        for scheme in [
            "http://example.com/x",
            "file:///etc/passwd",
            "steam://run/1",
        ] {
            let json = serde_json::json!({
                "name": "n",
                "description": "d",
                "url": scheme,
            });
            let err = serde_json::from_value::<ManifestRequirement>(json).unwrap_err();
            assert!(err.to_string().contains("https"), "got: {err}");
        }
    }

    #[test]
    fn deserialize_treats_blank_url_as_none() {
        let json = serde_json::json!({
            "name": "n",
            "description": "d",
            "url": "   ",
        });
        let r: ManifestRequirement = serde_json::from_value(json).unwrap();
        assert_eq!(r.url, None);
    }
}
