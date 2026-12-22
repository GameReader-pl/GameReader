use semver::Version as SemverVersion;
use serde::{Deserialize, Serialize};
use specta::Type;

/// Error returned when parsing a [`Version`] from a string fails. Mirrors
/// `semver::Error`.
pub type VersionError = semver::Error;

/// Semantic version (`major.minor.patch[-pre][+build]`) for a voice pack.
/// Wraps `semver::Version` so the rest of the codebase works with a concrete
/// type rather than the third-party alias.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type)]
pub struct Version(SemverVersion);

impl Version {
    /// Parses a semantic version string. Rejects prefixes (`v1.0.0`) and
    /// short forms (`1` or `1.0`) — full `MAJOR.MINOR.PATCH` is required.
    pub fn parse(value: &str) -> Result<Self, VersionError> {
        Ok(Self(SemverVersion::parse(value)?))
    }

    /// Borrows the underlying `semver::Version`.
    pub fn as_version(&self) -> &SemverVersion {
        &self.0
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    #[test]
    fn parse_accepts_simple_semver() {
        assert!(Version::parse("1.0.0").is_ok());
    }

    #[test]
    fn parse_accepts_two_digit_minor() {
        assert!(Version::parse("2.1.14").is_ok());
    }

    #[test]
    fn parse_accepts_pre_release_and_build_metadata() {
        assert!(Version::parse("1.0.0-rc.1+build.7").is_ok());
    }

    #[test]
    fn parse_rejects_major_only() {
        assert!(Version::parse("1").is_err());
    }

    #[test]
    fn parse_rejects_major_minor_only() {
        assert!(Version::parse("1.0").is_err());
    }

    #[test]
    fn parse_rejects_v_prefix() {
        assert!(Version::parse("v1.0.0").is_err());
    }

    #[test]
    fn parse_rejects_empty_string() {
        assert!(Version::parse("").is_err());
    }

    #[test]
    fn ordering_follows_semver() {
        let a = Version::parse("1.0.0").unwrap();
        let b = Version::parse("2.0.0").unwrap();
        assert!(a < b);
    }
}
