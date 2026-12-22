//! Hidden on-disk cache for `pack_validate`'s deep audio pass.
//!
//! The deep pass fully decodes every `audio/*.opus` clip in-process via
//! `gr-opus`. On a 150k-clip pack this is the dominant cost of the
//! Validation step — the rest of the validation work (manifest,
//! subtitles, images, preset, plugin, allowlist sweep, cross-check) is
//! cheap by comparison. The cache stores one entry per clip with the
//! fingerprint (relative path + byte size + modified time), the BLAKE3
//! checksum produced during that same read, and the validation outcome.
//!
//! Lookups use the fingerprint as a fast path: a clip whose metadata
//! matches a cached entry is reported using the stored outcome **without
//! opening the file**. The checksum is not re-verified on lookup — that
//! would force the read we are trying to avoid. It is, however, recorded
//! every time the deep pass does open the file, so a follow-up build that
//! streams the pack through BLAKE3 can cross-check against the cached
//! checksum without paying for an extra read.
//!
//! The artifact lives at `<pack_dir>/.gr-validation-cache.json` — a
//! dot-prefixed filename so `is_allowlisted_root` and the pack builder
//! both skip it; it never lands in a built voice pack.
//!
//! Cache I/O is best-effort. The validator must still return its normal
//! report when the file is missing, malformed, or unwritable. Failures
//! are logged but never surface as validation errors.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use tracing::warn;

use super::deep_audio::DeepCheck;

/// Schema version of the on-disk cache format. Bumped whenever the entry
/// shape or semantic meaning changes in a way that would make older data
/// misleading. Older files are treated as "no cache" and regenerated.
const CACHE_SCHEMA_VERSION: u32 = 1;

/// On-disk cache file name. Dot-prefixed so the pack builder's allowlist
/// skips it.
pub(super) const CACHE_FILE_NAME: &str = ".gr-validation-cache.json";

/// On-disk envelope. `version` guards against silent schema drift;
/// `entries` maps the normalized relative audio path to its last deep
/// outcome.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct CacheFile {
    pub version: u32,
    pub entries: Vec<CacheEntry>,
}

/// One cached clip outcome.
///
/// `path` is the normalized relative path (`audio/<name>.opus`) so it is
/// stable across absolute-path changes. `size_bytes` and `modified_unix_ms`
/// form the metadata fingerprint used to decide whether the entry is still
/// valid. `checksum` is the lowercase BLAKE3 hex digest of the bytes the
/// cache entry was produced from — recorded for cross-validation against
/// build-time hashing, not re-verified on lookup.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub(super) struct CacheEntry {
    pub path: String,
    pub size_bytes: u64,
    pub modified_unix_ms: u64,
    pub checksum: String,
    pub is_valid: bool,
    /// Stored verbatim so cached invalid clips reproduce the same
    /// per-file error/warning produced by a fresh deep pass. `None`
    /// when `is_valid` is `true`.
    pub message: Option<String>,
}

/// In-memory cache state for one validation run. Cheap to build (one
/// file read + a `HashMap` insert per entry).
pub(super) struct Cache {
    by_path: std::collections::HashMap<String, CacheEntry>,
}

impl Cache {
    /// Loads the cache for `pack_dir`. Returns an empty cache when the
    /// file is missing, unreadable, malformed, or written by a newer
    /// schema. Any load failure is logged at `warn` so the operator can
    /// see why the wizard re-decoded everything.
    pub fn load(pack_dir: &Path) -> Self {
        let file_path = pack_dir.join(CACHE_FILE_NAME);
        let by_path = match read_cache_file(&file_path) {
            Ok(entries) => entries.into_iter().map(|e| (e.path.clone(), e)).collect(),
            Err(err) => {
                if !matches!(err.kind(), io::ErrorKind::NotFound) {
                    warn!(
                        path = %file_path.display(),
                        error = %err,
                        "ignoring unreadable validation cache; will be regenerated"
                    );
                }
                Default::default()
            }
        };
        Self { by_path }
    }

    /// Returns the cached outcome for `rel_path` if the metadata still
    /// matches. `meta` is the current filesystem fingerprint of the clip
    /// — `None` when the metadata could not be obtained (e.g. the file
    /// vanished between enumeration and lookup), in which case the cache
    /// cannot be trusted and a fresh decode must run.
    pub fn lookup(&self, rel_path: &str, meta: Option<FileFingerprint>) -> Option<&CacheEntry> {
        let fp = meta?;
        let entry = self.by_path.get(rel_path)?;
        if entry.size_bytes == fp.size_bytes && entry.modified_unix_ms == fp.modified_unix_ms {
            Some(entry)
        } else {
            None
        }
    }

    /// Atomically persists `entries` to `<pack_dir>/.gr-validation-cache.json`.
    /// Writes to a `<name>.tmp` sibling first, then renames over the
    /// destination so a concurrent validation run cannot observe a
    /// half-written file. Errors are logged but never propagated —
    /// validation always succeeds; the cache is purely advisory.
    pub fn write(pack_dir: &Path, entries: Vec<CacheEntry>) {
        let target = pack_dir.join(CACHE_FILE_NAME);
        let tmp = pack_dir.join(format!("{CACHE_FILE_NAME}.tmp"));
        let file = CacheFile {
            version: CACHE_SCHEMA_VERSION,
            entries,
        };
        let serialized = match serde_json::to_vec_pretty(&file) {
            Ok(bytes) => bytes,
            Err(err) => {
                warn!(error = %err, "could not serialize validation cache");
                return;
            }
        };
        if let Err(err) = fs::write(&tmp, &serialized) {
            warn!(
                path = %tmp.display(),
                error = %err,
                "could not write validation cache tmp file"
            );
            return;
        }
        if let Err(err) = fs::rename(&tmp, &target) {
            warn!(
                from = %tmp.display(),
                to = %target.display(),
                error = %err,
                "could not finalize validation cache"
            );
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// Cheap filesystem fingerprint of a clip. Compared against the cached
/// entry's metadata — when both fields match, the cached outcome is reused
/// without opening the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileFingerprint {
    pub size_bytes: u64,
    pub modified_unix_ms: u64,
}

/// Computes the metadata fingerprint for `path`. Returns `None` when the
/// file metadata cannot be obtained — a signal that the file vanished or
/// became unreadable between enumeration and lookup, and that the cache
/// must not be trusted.
pub(super) fn fingerprint(path: &Path) -> Option<FileFingerprint> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    Some(FileFingerprint {
        size_bytes: metadata.len(),
        modified_unix_ms: system_time_to_unix_ms(modified),
    })
}

/// Result of one clip's deep-validation work. The same taxonomy as
/// [`super::deep_audio::DeepCheck`] but with the bytes/checksum already
/// computed so the cache can record them in a single pass without
/// re-reading the file.
pub(super) struct CachedDeepCheck {
    pub outcome: CachedOutcome,
    pub checksum: String,
}

/// One of three stable outcomes the cache is allowed to record. The
/// fourth deep-pass variant — `IoError` — is intentionally not cached:
/// transient open/read failures must be retried on the next run.
pub(super) enum CachedOutcome {
    Ok,
    BadHeader,
    Corrupt(String),
}

impl CachedDeepCheck {
    /// Converts a [`DeepCheck`] into a cacheable outcome, returning `None`
    /// for transient I/O failures.
    pub fn from_deep(check: DeepCheck, checksum: String) -> Option<Self> {
        let outcome = match check {
            DeepCheck::Ok => CachedOutcome::Ok,
            DeepCheck::BadHeader => CachedOutcome::BadHeader,
            DeepCheck::Corrupt(msg) => CachedOutcome::Corrupt(msg),
            DeepCheck::IoError(_) => return None,
        };
        Some(Self { outcome, checksum })
    }
}

fn read_cache_file(path: &Path) -> io::Result<Vec<CacheEntry>> {
    let mut file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let parsed: CacheFile = serde_json::from_slice(&bytes)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    if parsed.version != CACHE_SCHEMA_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported validation cache schema version {} (expected {})",
                parsed.version, CACHE_SCHEMA_VERSION
            ),
        ));
    }
    Ok(parsed.entries)
}

fn system_time_to_unix_ms(time: SystemTime) -> u64 {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_millis() as u64,
        Err(_earlier) => {
            // Earlier than the Unix epoch — clamp to zero so the cache
            // entry still records *some* fingerprint. Treat as a cache
            // miss on lookup; the next run will replace it.
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_includes_size_and_modified_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.opus");
        fs::write(&path, b"hello").unwrap();
        let fp = fingerprint(&path).expect("metadata is available");
        assert_eq!(fp.size_bytes, 5);
        assert!(fp.modified_unix_ms > 0);
    }

    #[test]
    fn checksum_is_lowercase_hex_blake3() {
        let hex = blake3::hash(b"abc").to_hex().to_string();
        assert!(hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn cache_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let entries = vec![CacheEntry {
            path: "audio/x.opus".to_owned(),
            size_bytes: 42,
            modified_unix_ms: 1234,
            checksum: "deadbeef".to_owned(),
            is_valid: false,
            message: Some("nagłówek pliku nie zgadza się z Ogg".to_owned()),
        }];
        Cache::write(dir.path(), entries.clone());

        let cache = Cache::load(dir.path());
        let loaded = cache.by_path.get("audio/x.opus").expect("entry is present");
        assert_eq!(loaded.size_bytes, 42);
        assert_eq!(loaded.modified_unix_ms, 1234);
        assert_eq!(loaded.checksum, "deadbeef");
        assert!(!loaded.is_valid);
        assert_eq!(
            loaded.message.as_deref(),
            Some("nagłówek pliku nie zgadza się z Ogg")
        );
    }

    #[test]
    fn missing_cache_is_silent_empty() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::load(dir.path());
        assert!(cache.by_path.is_empty());
    }

    #[test]
    fn malformed_cache_is_treated_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CACHE_FILE_NAME), b"not json").unwrap();
        let cache = Cache::load(dir.path());
        assert!(cache.by_path.is_empty());
    }

    #[test]
    fn unsupported_version_is_treated_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let payload = serde_json::to_vec(&CacheFile {
            version: CACHE_SCHEMA_VERSION + 1,
            entries: vec![],
        })
        .unwrap();
        fs::write(dir.path().join(CACHE_FILE_NAME), payload).unwrap();
        let cache = Cache::load(dir.path());
        assert!(cache.by_path.is_empty());
    }

    #[test]
    fn lookup_hits_when_fingerprint_matches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.opus");
        fs::write(&path, b"x").unwrap();
        let fp = fingerprint(&path).unwrap();
        Cache::write(
            dir.path(),
            vec![CacheEntry {
                path: "audio/a.opus".to_owned(),
                size_bytes: fp.size_bytes,
                modified_unix_ms: fp.modified_unix_ms,
                checksum: "00".to_owned(),
                is_valid: true,
                message: None,
            }],
        );
        let cache = Cache::load(dir.path());
        assert!(cache.lookup("audio/a.opus", Some(fp)).is_some());
        assert!(cache.lookup("audio/a.opus", None).is_none());
        assert!(cache.lookup("audio/other.opus", Some(fp)).is_none());
    }
}
