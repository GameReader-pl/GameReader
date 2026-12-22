use std::fmt;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use specta::Type;

/// An HTTPS repository root URL, normalized (no trailing slash).
///
/// A repository advertises its entire catalog as a single file relative to
/// this root: `/index.json`. The body is a `RootIndex` envelope with sibling
/// arrays for `voice_packs`, `presets`, and `plugins`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Type)]
pub struct RepositoryUrl(String);

/// Returned by [`RepositoryUrl::parse`] when the input fails validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryUrlError(RepositoryUrlErrorKind);

#[derive(Debug, Clone, PartialEq, Eq)]
enum RepositoryUrlErrorKind {
    /// Input string was empty or whitespace-only.
    Empty,
    /// Input string exceeded [`RepositoryUrl::MAX_LEN`] characters.
    TooLong,
    /// Input did not start with `https://`.
    NotHttps,
    /// Input started with `https://` but had no host component.
    Malformed,
}

impl RepositoryUrl {
    /// Hard upper bound on the stored URL length.
    const MAX_LEN: usize = 2048;
    /// Required URL scheme.
    const SCHEME: &'static str = "https://";

    /// Parses and normalizes a user-supplied URL. Requires the `https` scheme,
    /// a non-empty host, length within bounds, and strips any trailing slashes.
    pub fn parse(value: &str) -> Result<Self, RepositoryUrlError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(RepositoryUrlError(RepositoryUrlErrorKind::Empty));
        }
        let host = trimmed
            .strip_prefix(Self::SCHEME)
            .ok_or(RepositoryUrlError(RepositoryUrlErrorKind::NotHttps))?;
        if host.trim_matches('/').is_empty() {
            return Err(RepositoryUrlError(RepositoryUrlErrorKind::Malformed));
        }
        let normalized = trimmed.trim_end_matches('/').to_owned();
        if normalized.len() > Self::MAX_LEN {
            return Err(RepositoryUrlError(RepositoryUrlErrorKind::TooLong));
        }
        Ok(Self(normalized))
    }

    /// Wraps an already-validated value read from trusted storage without re-validating.
    pub fn from_trusted(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the underlying string slice (already normalized).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the absolute URL of the catalog index file (`<root>/index.json`).
    pub fn index_url(&self) -> String {
        format!("{}/index.json", self.0)
    }
}

impl fmt::Display for RepositoryUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for RepositoryUrl {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RepositoryUrl {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        RepositoryUrl::parse(&raw).map_err(de::Error::custom)
    }
}

impl fmt::Display for RepositoryUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            RepositoryUrlErrorKind::Empty => f.write_str("repository URL is empty"),
            RepositoryUrlErrorKind::TooLong => {
                f.write_str("repository URL exceeds 2048 characters")
            }
            RepositoryUrlErrorKind::NotHttps => {
                f.write_str("repository URL must use the https scheme")
            }
            RepositoryUrlErrorKind::Malformed => f.write_str("repository URL is missing a host"),
        }
    }
}

impl std::error::Error for RepositoryUrlError {}

#[cfg(test)]
mod tests {
    use super::RepositoryUrl;

    #[test]
    fn parse_accepts_https() {
        assert!(RepositoryUrl::parse("https://example.com").is_ok());
    }

    #[test]
    fn parse_strips_trailing_slash() {
        let url = RepositoryUrl::parse("https://example.com/repo/").unwrap();
        assert_eq!(url.as_str(), "https://example.com/repo");
    }

    #[test]
    fn parse_strips_multiple_trailing_slashes() {
        let url = RepositoryUrl::parse("https://example.com///").unwrap();
        assert_eq!(url.as_str(), "https://example.com");
    }

    #[test]
    fn parse_trims_surrounding_whitespace() {
        let url = RepositoryUrl::parse("  https://example.com  ").unwrap();
        assert_eq!(url.as_str(), "https://example.com");
    }

    #[test]
    fn parse_rejects_http() {
        assert!(RepositoryUrl::parse("http://example.com").is_err());
    }

    #[test]
    fn parse_rejects_empty() {
        assert!(RepositoryUrl::parse("").is_err());
        assert!(RepositoryUrl::parse("   ").is_err());
    }

    #[test]
    fn parse_rejects_scheme_without_host() {
        assert!(RepositoryUrl::parse("https://").is_err());
        assert!(RepositoryUrl::parse("https:///").is_err());
    }

    #[test]
    fn parse_rejects_too_long() {
        let url = format!("https://example.com/{}", "a".repeat(2048));
        assert!(RepositoryUrl::parse(&url).is_err());
    }

    #[test]
    fn builds_root_index_url() {
        let url = RepositoryUrl::parse("https://example.com/repo").unwrap();
        assert_eq!(url.index_url(), "https://example.com/repo/index.json");
    }

    #[test]
    fn deserialize_validates() {
        let ok: Result<RepositoryUrl, _> = serde_json::from_str("\"https://example.com/\"");
        assert_eq!(ok.unwrap().as_str(), "https://example.com");
        let err: Result<RepositoryUrl, _> = serde_json::from_str("\"http://example.com\"");
        assert!(err.is_err());
    }
}
