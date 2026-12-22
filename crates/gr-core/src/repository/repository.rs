use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;
use url::Url;

use super::repository_id::RepositoryId;
use super::repository_url::RepositoryUrl;

/// Display name of the repository seeded by the backend.
pub const OFFICIAL_REPOSITORY_NAME: &str = "GameReader Official";

/// Canonical root URL of the repository seeded by the backend.
pub const OFFICIAL_REPOSITORY_URL: &str = "https://voicepack.gamereader.pl";

/// A repository-backed HTTPS content source. The `id` is the local scoping key
/// under which this repository's cached catalog and installs are isolated.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct Repository {
    /// Local scoping key for this repository's cached catalog and installs.
    pub id: RepositoryId,
    /// Display name shown in the Repositories page.
    pub name: String,
    /// HTTPS URL the catalog is fetched from.
    pub url: RepositoryUrl,
    /// RFC3339 timestamp the repository was added.
    pub added_at: String,
    /// RFC3339 timestamp of the last successful catalog refresh, if any.
    pub last_refreshed_at: Option<String>,
    /// Whether the repository is active. A disabled repository is skipped by
    /// catalog refreshes and its not-yet-installed packs are hidden from the
    /// Library; already installed packs stay available. Rows persisted before
    /// this field existed are enabled.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Whether this is the backend-owned official repository. Built-in rows
    /// cannot be disabled, removed, or edited, and are seeded/adopted on every
    /// startup. The backend is authoritative for this flag; repositories added
    /// through the UI are always `false`. Rows persisted before this field
    /// existed load as `false`.
    ///
    /// The field is required in the generated bindings; legacy JSON may omit
    /// it and still deserializes as `false`.
    #[specta(optional = false)]
    pub built_in: bool,
}

fn default_enabled() -> bool {
    true
}

/// Deserialization mirror that keeps `built_in` optional on disk without
/// making it optional in the generated frontend type.
#[derive(Deserialize)]
struct RepositoryWire {
    id: RepositoryId,
    name: String,
    url: RepositoryUrl,
    added_at: String,
    last_refreshed_at: Option<String>,
    #[serde(default = "default_enabled")]
    enabled: bool,
    #[serde(default)]
    built_in: bool,
}

impl<'de> Deserialize<'de> for Repository {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = RepositoryWire::deserialize(deserializer)?;
        Ok(Self {
            id: wire.id,
            name: wire.name,
            url: wire.url,
            added_at: wire.added_at,
            last_refreshed_at: wire.last_refreshed_at,
            enabled: wire.enabled,
            built_in: wire.built_in,
        })
    }
}

impl Repository {
    /// Builds a fresh built-in official repository with a new local id.
    ///
    /// Startup calls this only when no row with the official URL exists; an
    /// existing row is adopted in place instead so its id, cached catalog and
    /// install ledger stay intact.
    pub fn official(added_at: impl Into<String>) -> Self {
        Self {
            id: RepositoryId::new(),
            name: OFFICIAL_REPOSITORY_NAME.to_owned(),
            url: RepositoryUrl::from_trusted(OFFICIAL_REPOSITORY_URL),
            added_at: added_at.into(),
            last_refreshed_at: None,
            enabled: true,
            built_in: true,
        }
    }
}

/// Returns `true` when `value` addresses the official repository root.
///
/// Matching is deliberately narrower than general URL handling:
/// [`RepositoryUrl::parse`] first applies the existing validation and trailing
/// slash normalization, then [`Url`] compares the scheme, host (case
/// insensitive), default HTTPS port, root path and absence of credentials,
/// query or fragment. That recognizes forms a user could previously enter —
/// `https://VOICEPACK.GAMEREADER.PL/` or
/// `https://voicepack.gamereader.pl:443` — without changing how unrelated
/// repository URLs are stored. Invalid URLs are simply not a match.
pub fn is_official_repository_url(value: &str) -> bool {
    let Ok(normalized) = RepositoryUrl::parse(value) else {
        return false;
    };
    let Ok(candidate) = Url::parse(normalized.as_str()) else {
        return false;
    };
    let official = official_root_url();
    candidate.scheme() == official.scheme()
        && candidate.username().is_empty()
        && candidate.password().is_none()
        && candidate.host_str().is_some_and(|host| {
            host.trim_end_matches('.')
                .eq_ignore_ascii_case(official.host_str().expect("official URL has a host"))
        })
        && candidate.port_or_known_default() == official.port_or_known_default()
        && candidate.path() == official.path()
        && candidate.query().is_none()
        && candidate.fragment().is_none()
}

fn official_root_url() -> &'static Url {
    static OFFICIAL: OnceLock<Url> = OnceLock::new();
    OFFICIAL.get_or_init(|| {
        Url::parse(OFFICIAL_REPOSITORY_URL).expect("OFFICIAL_REPOSITORY_URL is a valid URL")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_repository_is_enabled_and_built_in() {
        let repo = Repository::official("2026-11-28T10:00:00Z");
        assert_eq!(repo.name, OFFICIAL_REPOSITORY_NAME);
        assert_eq!(repo.url.as_str(), OFFICIAL_REPOSITORY_URL);
        assert!(repo.enabled);
        assert!(repo.built_in);
        assert_eq!(repo.added_at, "2026-11-28T10:00:00Z");
        assert_eq!(repo.last_refreshed_at, None);
    }

    #[test]
    fn official_url_matching_uses_normalized_urls() {
        for equivalent in [
            OFFICIAL_REPOSITORY_URL,
            "  https://voicepack.gamereader.pl///  ",
            "https://VOICEPACK.GAMEREADER.PL/",
            "https://voicepack.gamereader.pl:443",
            "https://VOICEPACK.GAMEREADER.PL:443/",
            "https://voicepack.gamereader.pl.",
        ] {
            assert!(
                is_official_repository_url(equivalent),
                "{equivalent} must match the official root"
            );
        }
        for unrelated in [
            "https://voicepack.gamereader.pl/other",
            "https://voicepack.gamereader.pl:444",
            "https://voicepack.gamereader.pl.evil.example",
            "https://user@voicepack.gamereader.pl",
            "https://voicepack.gamereader.pl?x=1",
            "https://voicepack.gamereader.pl#frag",
            "http://voicepack.gamereader.pl",
            "not a url",
        ] {
            assert!(
                !is_official_repository_url(unrelated),
                "{unrelated} must not match the official root"
            );
        }
    }

    #[test]
    fn legacy_repository_json_loads_built_in_as_false() {
        let repo: Repository = serde_json::from_value(serde_json::json!({
            "id": RepositoryId::new(),
            "name": "Legacy",
            "url": "https://example.com/repo",
            "added_at": "2026-01-01T00:00:00Z",
            "last_refreshed_at": null,
        }))
        .expect("legacy repository");
        assert!(!repo.built_in);
    }
}
