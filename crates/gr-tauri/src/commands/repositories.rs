use std::fmt;
use std::path::Path;

use gr_core::{
    ArtifactDownloader, CatalogFetcher, CatalogItemView, CatalogPage, CatalogQuery, EntryMeta,
    LibraryQuery, Repository, RepositoryError, RepositoryId, RepositoryUrl, Version,
    VoicePackError,
};
use gr_db::Database;
use gr_library::{now_rfc3339, VoicePackLibrary};
use gr_repository::{ReqwestArtifactDownloader, ReqwestCatalogFetcher};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;
use uuid::Uuid;

use crate::commands::voice_packs::ensure_not_active;
use crate::error::command_error;
use crate::library_events::emit_library_changed;
use crate::library_paths::library_root;
use crate::pack_work::PackWork;
use crate::repository_events::ArtifactDownloadProgress;
use crate::session_events::SharedSession;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const NAME_MAX_LEN: usize = 256;

/// Machine-readable reason for a protected repository mutation failing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedRepositoryErrorCode {
    /// The repository is the backend-owned official source. It cannot be
    /// disabled, removed, or edited.
    BuiltIn,
}

/// Typed rejection for a mutation of the protected official repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProtectedRepositoryError {
    /// Machine-readable protected-mutation category.
    pub code: ProtectedRepositoryErrorCode,
    /// Human-readable error text.
    pub message: String,
}

/// Error returned by the repository mutation commands (`remove_repository`,
/// `set_repository_enabled`).
///
/// A protected mutation of the built-in official source is a typed object
/// (`{ code: "built_in", message }`) so the frontend can branch without string
/// matching. Every unrelated failure keeps the previous plain string shape,
/// byte-for-byte identical to the old `String` command errors, so existing
/// display paths are unchanged. Non-mutating repository commands still return
/// `String` errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(untagged)]
pub enum RepositoryMutationError {
    /// A mutation of the backend-owned official repository.
    Protected(ProtectedRepositoryError),
    /// Any unrelated backend failure, serialized exactly like the previous
    /// command error string.
    Message(String),
}

impl RepositoryMutationError {
    fn not_found(id: RepositoryId) -> Self {
        Self::Message(RepositoryError::NotFound(id).to_string())
    }
}

impl From<RepositoryError> for RepositoryMutationError {
    fn from(error: RepositoryError) -> Self {
        match &error {
            RepositoryError::ProtectedBuiltIn => Self::Protected(ProtectedRepositoryError {
                code: ProtectedRepositoryErrorCode::BuiltIn,
                message: error.to_string(),
            }),
            _ => Self::Message(error.to_string()),
        }
    }
}

impl fmt::Display for RepositoryMutationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protected(error) => f.write_str(&error.message),
            Self::Message(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RepositoryMutationError {}

/// Shared HTTP adapters (one `reqwest::Client` reused by both). Managed as
/// `OnceLock<RepoHttp>` Tauri state so the client (and its TLS setup) is only
/// built on first actual repository fetch/download — offline-only sessions
/// with no configured repositories never pay for it.
#[derive(Debug)]
pub struct RepoHttp {
    pub fetcher: ReqwestCatalogFetcher,
    pub downloader: ReqwestArtifactDownloader,
}

impl RepoHttp {
    #[must_use]
    pub fn new() -> Self {
        let client = reqwest::Client::new();
        Self {
            fetcher: ReqwestCatalogFetcher::new(client.clone()),
            downloader: ReqwestArtifactDownloader::new(client),
        }
    }
}

impl Default for RepoHttp {
    fn default() -> Self {
        Self::new()
    }
}

pub type SharedRepoHttp = std::sync::OnceLock<RepoHttp>;

/// Relative path (under the app data dir, forward slashes) of a voice-pack
/// install's leaf folder: `library/<repo>/voice-packs/<entry>`.
fn entry_rel_dir(repository_id: RepositoryId, entry_id: Uuid, kind: &str) -> String {
    format!("library/{repository_id}/{kind}/{entry_id}")
}

/// Blocks an install when the entry requires a newer app version than this build.
fn ensure_app_version(meta: &EntryMeta) -> Result<(), RepositoryError> {
    if let Some(required) = &meta.min_app_version {
        let current =
            Version::parse(APP_VERSION).map_err(|e| RepositoryError::Parse(e.to_string()))?;
        if current.as_version() < required.as_version() {
            return Err(RepositoryError::IncompatibleAppVersion {
                required: required.to_string(),
                current: APP_VERSION.to_owned(),
            });
        }
    }
    Ok(())
}

/// Pre-flight disk-space check against the entry's declared size, so a multi-GB
/// download is not started when it cannot possibly fit.
fn ensure_disk_space(dir: &Path, required: u64) -> Result<(), VoicePackError> {
    std::fs::create_dir_all(dir).map_err(|e| VoicePackError::IoError {
        path: dir.to_path_buf(),
        source: e,
    })?;
    let available = fs4::free_space(dir).unwrap_or(u64::MAX);
    if available < required {
        return Err(VoicePackError::InsufficientDiskSpace {
            required,
            available,
        });
    }
    Ok(())
}

fn verify_checksum(expected: &str, actual: &str) -> Result<(), RepositoryError> {
    if expected.eq_ignore_ascii_case(actual) {
        Ok(())
    } else {
        Err(RepositoryError::ChecksumMismatch {
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        })
    }
}

/// Downloads `meta`'s artifact to `dest` and verifies its blake3 checksum
/// against the catalog's declared digest, running `cleanup` before
/// returning if either step fails. Shared by `install_voice_pack_entry` and
/// `update_voice_pack_entry`, which differ only in what `cleanup` removes (a
/// lone temp file vs. a whole staging folder).
async fn download_verified(
    http: &RepoHttp,
    meta: &EntryMeta,
    dest: &Path,
    progress: &(impl Fn(u64, Option<u64>) + Send + Sync),
    cleanup: impl Fn(),
) -> Result<String, RepositoryError> {
    let checksum = http
        .downloader
        .download_to(&meta.download_url, dest, progress)
        .await
        .inspect_err(|_| cleanup())?;
    verify_checksum(&meta.checksum, &checksum).inspect_err(|_| cleanup())?;
    Ok(checksum)
}

fn filename_from_url(url: &str, fallback: &str) -> String {
    url.rsplit('/')
        .find(|seg| !seg.is_empty())
        .map(|seg| seg.split(['?', '#']).next().unwrap_or(seg).to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// Fetches a repository's catalog and replaces the cached copy. Shared by the
/// refresh commands and the startup background refresh.
pub(crate) async fn refresh_one(
    db: &Database,
    http: &RepoHttp,
    repo: &Repository,
) -> Result<(), RepositoryError> {
    let catalog = http.fetcher.fetch(&repo.url).await?;
    db.repositories().replace_catalog(repo.id, &catalog).await?;
    db.repositories()
        .set_last_refreshed(repo.id, &now_rfc3339())
        .await?;
    tracing::info!(repository_id = %repo.id, "refreshed repository catalog");
    Ok(())
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state), err)]
pub async fn list_repositories(state: State<'_, Database>) -> Result<Vec<Repository>, String> {
    state.repositories().list().await.map_err(command_error)
}

/// Builds and persists a user-added repository.
///
/// Kept separate from the network refresh so the duplicate-add contract is
/// testable without an HTTP server. The persisted row is always a user
/// repository (`built_in: false`); the official row is seeded by the database
/// bootstrap instead, and equivalent official-root spellings are rejected by
/// the store as duplicates before they can become a removable copy.
async fn add_repository_record(
    db: &Database,
    name: String,
    url: RepositoryUrl,
) -> Result<Repository, RepositoryError> {
    let repo = Repository {
        id: RepositoryId::new(),
        name,
        url,
        added_at: now_rfc3339(),
        last_refreshed_at: None,
        enabled: true,
        built_in: false,
    };
    db.repositories().add(&repo).await?;
    Ok(repo)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, http))]
pub async fn add_repository(
    state: State<'_, Database>,
    http: State<'_, SharedRepoHttp>,
    name: String,
    url: String,
) -> Result<Repository, String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > NAME_MAX_LEN {
        return Err(format!(
            "repository name must be 1..={NAME_MAX_LEN} characters"
        ));
    }
    let url = RepositoryUrl::parse(&url).map_err(command_error)?;
    let repo = add_repository_record(&state, name, url)
        .await
        .map_err(command_error)?;

    // Best-effort immediate refresh so the catalog is available right away.
    let http = http.get_or_init(RepoHttp::new);
    if let Err(e) = refresh_one(&state, http, &repo).await {
        tracing::warn!(repository_id = %repo.id, error = %e, "initial refresh failed");
    }
    Ok(repo)
}

/// Removes a user-added repository. The store enforces the built-in guard so
/// every backend caller is protected, not only this command.
async fn remove_repository_record(
    db: &Database,
    id: RepositoryId,
) -> Result<(), RepositoryMutationError> {
    db.repositories().remove(id).await?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
pub async fn remove_repository(
    state: State<'_, Database>,
    id: RepositoryId,
) -> Result<(), RepositoryMutationError> {
    remove_repository_record(&state, id).await
}

/// Enables or disables a repository. The store rejects disabling the built-in
/// official source while still allowing an idempotent re-enable.
async fn set_repository_enabled_record(
    db: &Database,
    id: RepositoryId,
    enabled: bool,
) -> Result<(), RepositoryMutationError> {
    if db
        .repositories()
        .set_enabled(id, enabled)
        .await
        .map_err(RepositoryMutationError::from)?
    {
        Ok(())
    } else {
        Err(RepositoryMutationError::not_found(id))
    }
}

/// Enables or disables a repository. A disabled one is skipped by refreshes and
/// hides its not-yet-installed packs from the Library.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
pub async fn set_repository_enabled(
    state: State<'_, Database>,
    id: RepositoryId,
    enabled: bool,
) -> Result<(), RepositoryMutationError> {
    set_repository_enabled_record(&state, id, enabled).await
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, http))]
pub async fn refresh_repository(
    state: State<'_, Database>,
    http: State<'_, SharedRepoHttp>,
    id: RepositoryId,
) -> Result<(), String> {
    let repo = state
        .repositories()
        .get(id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| RepositoryError::NotFound(id).to_string())?;
    refresh_one(&state, http.get_or_init(RepoHttp::new), &repo)
        .await
        .map_err(command_error)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, http))]
pub async fn refresh_all_repositories(
    state: State<'_, Database>,
    http: State<'_, SharedRepoHttp>,
) -> Result<(), String> {
    let repos = state.repositories().list().await.map_err(command_error)?;
    let http = http.get_or_init(RepoHttp::new);
    for repo in repos.iter().filter(|repo| repo.enabled) {
        if let Err(e) = refresh_one(&state, http, repo).await {
            tracing::warn!(repository_id = %repo.id, error = %e, "refresh failed");
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
/// Discover tab: what the enabled repositories advertise, with install and
/// update state derived at read time.
pub async fn query_discover(
    state: State<'_, Database>,
    query: CatalogQuery,
) -> Result<CatalogPage, String> {
    state
        .repositories()
        .query_discover(&query)
        .await
        .map_err(command_error)
}

/// "Moja Biblioteka" tab and the session pack picker: every installed pack,
/// independent of the catalog cache.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state))]
pub async fn list_library(
    state: State<'_, Database>,
    query: LibraryQuery,
) -> Result<Vec<CatalogItemView>, String> {
    state
        .repositories()
        .list_library(&query)
        .await
        .map_err(command_error)
}

/// Builds a progress callback that emits `ArtifactDownloadProgress` to the UI.
fn progress_emitter(
    app: AppHandle,
    repository_id: RepositoryId,
    entry_id: Uuid,
) -> impl Fn(u64, Option<u64>) + Send + Sync {
    move |downloaded, total| {
        let _ = ArtifactDownloadProgress {
            repository_id,
            entry_id,
            downloaded,
            total,
        }
        .emit(&app);
    }
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, http, app, pack_work))]
pub async fn install_voice_pack_entry(
    state: State<'_, Database>,
    http: State<'_, SharedRepoHttp>,
    app: AppHandle,
    pack_work: State<'_, PackWork>,
    repository_id: RepositoryId,
    entry_id: Uuid,
) -> Result<(), String> {
    let _work = pack_work.begin().await;
    let entry = state
        .repositories()
        .voice_pack_entry(repository_id, entry_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| "voice pack entry not found".to_string())?;
    ensure_app_version(&entry.meta).map_err(command_error)?;

    if state
        .voice_packs()
        .find_by_checksum(&entry.meta.checksum)
        .await
        .map_err(command_error)?
        .is_some()
    {
        return Err(command_error(VoicePackError::DuplicateByChecksum(
            entry.meta.checksum,
        )));
    }

    // Each install gets its own folder under library/<repo>/voice-packs/<entry>/,
    // so the same catalog UUID from two repositories is fully independent.
    let rel_dir = entry_rel_dir(repository_id, entry_id, "voice-packs");
    let filename = filename_from_url(&entry.meta.download_url, "pack.zip");
    let rel_path = format!("{rel_dir}/{filename}");
    let root = library_root(&app, &state).await?;
    let dir = root.join(&rel_dir);
    ensure_disk_space(&dir, entry.meta.file_size_bytes).map_err(command_error)?;

    // Stream the download into that folder so it can be moved (not copied) into
    // place — peak disk stays at one pack size, not two.
    let tmp = dir.join(".download.tmp");
    let progress = progress_emitter(app.clone(), repository_id, entry_id);
    let http = http.get_or_init(RepoHttp::new);
    let checksum = download_verified(http, &entry.meta, &tmp, &progress, || {
        let _ = std::fs::remove_file(&tmp);
    })
    .await
    .map_err(command_error)?;

    // Move the verified download into place (independent per install; no dedup).
    let lib = VoicePackLibrary::new(root, state.voice_packs());
    let pack = lib
        .import_downloaded_zip(&tmp, &rel_path, &checksum)
        .await
        .map_err(command_error)?;

    state
        .repositories()
        .record_voice_pack_install(repository_id, entry_id, pack.id, &now_rfc3339())
        .await
        .map_err(command_error)?;
    tracing::info!(repository_id = %repository_id, %entry_id, voice_pack_id = %pack.id, "installed voice pack");
    emit_library_changed(&app);
    // Download + install finished: play a confirmation sound from `resources/sfx/`.
    crate::sfx::play_by_name(&app, "dowlondcomp", 0.7);
    Ok(())
}

/// Updates an already-installed repository entry to the catalog's current
/// version. Returns `true` when an update was applied, `false` when the
/// installed pack is already at (or ahead of) the catalog's version — a
/// no-op, not an error, so a stale "Update" click after another update
/// already landed (or another session updated it first) does nothing rather
/// than failing.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, http, app, session, pack_work))]
pub async fn update_voice_pack_entry(
    state: State<'_, Database>,
    http: State<'_, SharedRepoHttp>,
    app: AppHandle,
    session: State<'_, SharedSession>,
    pack_work: State<'_, PackWork>,
    repository_id: RepositoryId,
    entry_id: Uuid,
) -> Result<bool, String> {
    let _work = pack_work.begin().await;
    // Independent lookups: the catalog entry and the ledger's current install
    // for it don't depend on each other's results.
    let (entry, old_pack_id) = tokio::try_join!(
        async {
            state
                .repositories()
                .voice_pack_entry(repository_id, entry_id)
                .await
                .map_err(command_error)?
                .ok_or_else(|| "voice pack entry not found".to_string())
        },
        async {
            state
                .repositories()
                .voice_pack_install(repository_id, entry_id)
                .await
                .map_err(command_error)?
                .ok_or_else(|| {
                    command_error(RepositoryError::NotInstalled {
                        repository_id,
                        entry_id,
                    })
                })
        },
    )?;
    let old_pack = state
        .voice_packs()
        .find_by_id(old_pack_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| {
            command_error(RepositoryError::NotInstalled {
                repository_id,
                entry_id,
            })
        })?;
    if entry.meta.version <= old_pack.version {
        return Ok(false);
    }
    ensure_app_version(&entry.meta).map_err(command_error)?;
    ensure_not_active(&session, old_pack_id).await?;

    // Downloaded to a staging leaf folder distinct from the install's own
    // (`.../voice-packs/<entry>/`) — that folder is deleted whole once the
    // old install is removed below, so the freshly downloaded artifact must
    // live somewhere else until then.
    let staging_rel_dir = entry_rel_dir(repository_id, entry_id, "voice-pack-updates");
    let filename = filename_from_url(&entry.meta.download_url, "pack.zip");
    let root = library_root(&app, &state).await?;
    let staging_dir = root.join(&staging_rel_dir);
    ensure_disk_space(&staging_dir, entry.meta.file_size_bytes).map_err(command_error)?;

    let tmp = staging_dir.join(".download.tmp");
    let progress = progress_emitter(app.clone(), repository_id, entry_id);
    let http = http.get_or_init(RepoHttp::new);
    let clear_staging = || {
        let _ = std::fs::remove_dir_all(&staging_dir);
    };
    let checksum = download_verified(http, &entry.meta, &tmp, &progress, clear_staging)
        .await
        .map_err(command_error)?;

    // Verified good bytes are staged: safe to drop the old install now. A
    // failure from here on leaves the entry uninstalled (the ledger row is
    // only repointed on success) rather than resurrecting the old version —
    // the same soft-inconsistency tradeoff `uninstall_voice_pack_entry`
    // already accepts, repaired by a manual reinstall.
    let lib = VoicePackLibrary::new(root, state.voice_packs());
    lib.remove(old_pack_id)
        .await
        .inspect_err(|_| clear_staging())
        .map_err(command_error)?;

    let rel_dir = entry_rel_dir(repository_id, entry_id, "voice-packs");
    let rel_path = format!("{rel_dir}/{filename}");
    let new_pack = lib
        .import_downloaded_zip(&tmp, &rel_path, &checksum)
        .await
        .inspect_err(|_| clear_staging())
        .map_err(command_error)?;
    clear_staging();

    state
        .repositories()
        .record_voice_pack_install(repository_id, entry_id, new_pack.id, &now_rfc3339())
        .await
        .map_err(command_error)?;
    tracing::info!(repository_id = %repository_id, %entry_id, old_voice_pack_id = %old_pack_id, new_voice_pack_id = %new_pack.id, "updated voice pack");
    emit_library_changed(&app);
    crate::sfx::play_by_name(&app, "dowlondcomp", 0.7);
    Ok(true)
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(state, app, session, pack_work))]
pub async fn uninstall_voice_pack_entry(
    state: State<'_, Database>,
    app: AppHandle,
    session: State<'_, SharedSession>,
    pack_work: State<'_, PackWork>,
    repository_id: RepositoryId,
    entry_id: Uuid,
) -> Result<(), String> {
    let _work = pack_work.begin().await;
    let store = state.repositories();
    let Some(pack_id) = store
        .voice_pack_install(repository_id, entry_id)
        .await
        .map_err(command_error)?
    else {
        // Already uninstalled: install state is derived from the ledger, so
        // there is nothing left to clear.
        return Ok(());
    };
    ensure_not_active(&session, pack_id).await?;
    store
        .remove_voice_pack_install(repository_id, entry_id)
        .await
        .map_err(command_error)?;

    // Each install is independent, so the pack (row + file + leaf folder) is
    // always removed.
    let lib = VoicePackLibrary::new(library_root(&app, &state).await?, state.voice_packs());
    if let Err(e) = lib.remove(pack_id).await {
        tracing::warn!(voice_pack_id = %pack_id, error = %e, "failed to delete pack files");
    }
    emit_library_changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{ContentType, Name, SortDir, SortField};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn vp_query(repository_id: RepositoryId) -> CatalogQuery {
        CatalogQuery {
            content_type: ContentType::VoicePacks,
            repository_ids: vec![repository_id],
            search: None,
            sort: SortField::Title,
            sort_dir: SortDir::Asc,
            limit: 50,
            offset: 0,
        }
    }

    async fn mount_json(server: &MockServer, p: &str, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    fn sample_meta(overrides: impl FnOnce(&mut EntryMeta)) -> EntryMeta {
        let mut meta = EntryMeta {
            id: Uuid::new_v4(),
            name: Name::new("Test Pack"),
            version: Version::parse("1.0.0").unwrap(),
            download_url: "https://example.com/pack.zip".to_owned(),
            file_size_bytes: 10,
            checksum: "abc123".to_owned(),
            description: None,
            published_at: None,
            min_app_version: None,
        };
        overrides(&mut meta);
        meta
    }

    // ---- entry_rel_dir ----

    #[test]
    fn entry_rel_dir_formats_expected_path() {
        let repo_id = RepositoryId::new();
        let entry_id = Uuid::new_v4();
        let rel = entry_rel_dir(repo_id, entry_id, "voice-packs");
        assert_eq!(rel, format!("library/{repo_id}/voice-packs/{entry_id}"));
    }

    // ---- ensure_app_version ----

    #[test]
    fn ensure_app_version_allows_missing_requirement() {
        assert!(ensure_app_version(&sample_meta(|_| {})).is_ok());
    }

    #[test]
    fn ensure_app_version_allows_requirement_at_or_below_current() {
        let meta = sample_meta(|m| m.min_app_version = Some(Version::parse("0.0.1").unwrap()));
        assert!(ensure_app_version(&meta).is_ok());
    }

    #[test]
    fn ensure_app_version_rejects_newer_requirement() {
        let meta = sample_meta(|m| m.min_app_version = Some(Version::parse("999.0.0").unwrap()));
        let err = ensure_app_version(&meta).unwrap_err();
        assert!(
            matches!(err, RepositoryError::IncompatibleAppVersion { .. }),
            "got: {err:?}"
        );
    }

    // ---- ensure_disk_space ----

    #[test]
    fn ensure_disk_space_creates_dir_and_accepts_small_requirement() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("nested").join("dest");
        assert!(!dir.exists());
        ensure_disk_space(&dir, 10).unwrap();
        assert!(
            dir.exists(),
            "the destination dir is created as a side effect"
        );
    }

    #[test]
    fn ensure_disk_space_rejects_an_impossible_requirement() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("dest2");
        // No real volume reports u64::MAX bytes free, so this deterministically
        // exercises the insufficient-space branch.
        let err = ensure_disk_space(&dir, u64::MAX).unwrap_err();
        assert!(
            matches!(err, VoicePackError::InsufficientDiskSpace { .. }),
            "got: {err:?}"
        );
    }

    // ---- verify_checksum ----

    #[test]
    fn verify_checksum_is_case_insensitive() {
        assert!(verify_checksum("ABC123", "abc123").is_ok());
    }

    #[test]
    fn verify_checksum_rejects_mismatch() {
        let err = verify_checksum("abc123", "def456").unwrap_err();
        assert!(
            matches!(err, RepositoryError::ChecksumMismatch { .. }),
            "got: {err:?}"
        );
    }

    // ---- filename_from_url ----

    #[test]
    fn filename_from_url_extracts_the_last_path_segment() {
        assert_eq!(
            filename_from_url("https://x.com/a/b/pack.zip", "fallback.zip"),
            "pack.zip"
        );
    }

    #[test]
    fn filename_from_url_strips_query_and_fragment() {
        assert_eq!(
            filename_from_url("https://x.com/pack.zip?token=abc", "fallback.zip"),
            "pack.zip"
        );
        assert_eq!(
            filename_from_url("https://x.com/pack.zip#frag", "fallback.zip"),
            "pack.zip"
        );
    }

    #[test]
    fn filename_from_url_falls_back_when_no_usable_segment_remains() {
        assert_eq!(filename_from_url("", "fallback.zip"), "fallback.zip");
        assert_eq!(filename_from_url("///", "fallback.zip"), "fallback.zip");
        assert_eq!(
            filename_from_url("https://x.com/?abc=1", "fallback.zip"),
            "fallback.zip",
            "a query-only trailing segment strips to empty"
        );
    }

    // ---- download_verified ----

    #[tokio::test]
    async fn download_verified_succeeds_and_writes_the_file() {
        let server = MockServer::start().await;
        let payload = b"hello world".to_vec();
        let checksum = blake3::hash(&payload).to_hex().to_string();
        Mock::given(method("GET"))
            .and(path("/pack.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .mount(&server)
            .await;

        let http = RepoHttp::new();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dl.zip");
        let meta = sample_meta(|m| {
            m.download_url = format!("{}/pack.zip", server.uri());
            m.checksum = checksum.clone();
        });

        let result = download_verified(&http, &meta, &dest, &|_d, _t| {}, || {}).await;
        assert!(result.is_ok(), "got: {result:?}");
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }

    #[tokio::test]
    async fn download_verified_runs_cleanup_on_checksum_mismatch() {
        let server = MockServer::start().await;
        let payload = b"hello world".to_vec();
        Mock::given(method("GET"))
            .and(path("/pack.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .mount(&server)
            .await;

        let http = RepoHttp::new();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dl.zip");
        let meta = sample_meta(|m| {
            m.download_url = format!("{}/pack.zip", server.uri());
            m.checksum =
                "0000000000000000000000000000000000000000000000000000000000000000".to_owned();
        });

        let cleaned = std::sync::atomic::AtomicBool::new(false);
        let result = download_verified(&http, &meta, &dest, &|_d, _t| {}, || {
            cleaned.store(true, std::sync::atomic::Ordering::SeqCst);
        })
        .await;
        assert!(result.is_err());
        assert!(
            cleaned.load(std::sync::atomic::Ordering::SeqCst),
            "cleanup must run when the checksum doesn't match"
        );
    }

    // ---- refresh_one ----

    #[tokio::test]
    async fn refresh_one_caches_the_catalog_and_stamps_last_refreshed() {
        let server = MockServer::start().await;
        mount_json(
            &server,
            "/index.json",
            serde_json::json!({
                "schema_version": "1.0.0",
                "generated_at": "2026-07-02T22:10:01Z",
                "voice_packs": []
            }),
        )
        .await;

        let dir = tempfile::tempdir().unwrap();
        let db = gr_db::Database::open(dir.path()).await.unwrap();
        db.migrate().await.unwrap();

        let repo = Repository {
            id: RepositoryId::new(),
            name: "Main".to_owned(),
            url: RepositoryUrl::from_trusted(server.uri()),
            added_at: "2026-06-27T10:00:00Z".to_owned(),
            last_refreshed_at: None,
            enabled: true,
            built_in: false,
        };
        db.repositories().add(&repo).await.unwrap();

        let http = RepoHttp::new();
        // Success here means `refresh_one` completed its whole sequence
        // (fetch -> replace_catalog -> set_last_refreshed) without error.
        // Deliberately not re-reading the row via `.get()` afterwards:
        // `Repository::url` round-trips through a validating deserializer
        // that (correctly, for real https-only catalogs) rejects the
        // plain-http mock server URL `from_trusted` bypassed only for the
        // outgoing fetch above.
        refresh_one(&db, &http, &repo).await.expect("refresh");

        let page = db
            .repositories()
            .query_discover(&vp_query(repo.id))
            .await
            .expect("query catalog after refresh");
        assert_eq!(page.total, 0, "the mounted index had no voice packs");
    }

    #[tokio::test]
    async fn refresh_one_propagates_fetch_errors() {
        // No mock mounted: the fetch itself must fail, and `refresh_one` must
        // surface that error rather than silently caching nothing.
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let db = gr_db::Database::open(dir.path()).await.unwrap();
        db.migrate().await.unwrap();

        let repo = Repository {
            id: RepositoryId::new(),
            name: "Main".to_owned(),
            url: RepositoryUrl::from_trusted(server.uri()),
            added_at: "2026-06-27T10:00:00Z".to_owned(),
            last_refreshed_at: None,
            enabled: true,
            built_in: false,
        };
        db.repositories().add(&repo).await.unwrap();

        let http = RepoHttp::new();
        let result = refresh_one(&db, &http, &repo).await;
        assert!(result.is_err());
    }

    // ---- built-in official repository contract ----

    async fn memory_db() -> gr_db::Database {
        gr_db::Database::open_memory()
            .await
            .expect("open memory db")
    }

    async fn official(db: &gr_db::Database) -> Repository {
        db.repositories()
            .list()
            .await
            .expect("list repositories")
            .into_iter()
            .find(|repository| repository.built_in)
            .expect("built-in official repository")
    }

    #[tokio::test]
    async fn add_record_persists_user_repository_with_built_in_false() {
        let db = memory_db().await;
        let repo = add_repository_record(
            &db,
            "Mine".to_owned(),
            RepositoryUrl::parse("https://example.com/mine").unwrap(),
        )
        .await
        .expect("add user repository");

        assert!(!repo.built_in);
        assert!(repo.enabled);
        let listed = db.repositories().list().await.expect("list");
        assert!(listed
            .iter()
            .any(|candidate| candidate.id == repo.id && !candidate.built_in));
        assert_eq!(
            listed
                .iter()
                .filter(|candidate| candidate.url.as_str() == gr_core::OFFICIAL_REPOSITORY_URL)
                .count(),
            1,
            "the official seed stays unique"
        );
    }

    #[tokio::test]
    async fn add_record_rejects_duplicate_official_url() {
        let db = memory_db().await;
        for url in [
            gr_core::OFFICIAL_REPOSITORY_URL,
            "https://voicepack.gamereader.pl/",
            "https://VOICEPACK.GAMEREADER.PL",
            "https://voicepack.gamereader.pl:443",
            "https://VOICEPACK.GAMEREADER.PL:443/",
        ] {
            let error = add_repository_record(
                &db,
                "Duplicate official".to_owned(),
                RepositoryUrl::parse(url).unwrap(),
            )
            .await
            .expect_err("duplicate official URL");
            assert!(
                matches!(error, RepositoryError::DuplicateUrl(_)),
                "got: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn add_repository_command_rejects_equivalent_official_root_urls() {
        use tauri::Manager;

        let db = memory_db().await;
        let app = tauri::test::mock_app();
        app.manage(db);
        app.manage(SharedRepoHttp::new());

        for url in [
            gr_core::OFFICIAL_REPOSITORY_URL,
            "https://VOICEPACK.GAMEREADER.PL",
            "https://voicepack.gamereader.pl:443",
            "https://VOICEPACK.GAMEREADER.PL:443/",
        ] {
            let error = add_repository(
                app.state::<gr_db::Database>(),
                app.state::<SharedRepoHttp>(),
                "Duplicate official".to_owned(),
                url.to_owned(),
            )
            .await
            .expect_err("equivalent official URL must be rejected");
            assert!(
                error.contains("already exists"),
                "expected duplicate URL error, got: {error}"
            );
        }

        let listed = app
            .state::<gr_db::Database>()
            .repositories()
            .list()
            .await
            .expect("list repositories");
        assert_eq!(
            listed
                .iter()
                .filter(|repository| gr_core::is_official_repository_url(repository.url.as_str()))
                .count(),
            1,
            "no removable official copy was added"
        );
    }

    #[tokio::test]
    async fn remove_command_rejects_built_in_with_typed_error() {
        let db = memory_db().await;
        let official = official(&db).await;
        let error = remove_repository_record(&db, official.id)
            .await
            .expect_err("built-in remove is protected");
        let protected = match error {
            RepositoryMutationError::Protected(protected) => protected,
            other => panic!("expected typed protected error, got: {other:?}"),
        };
        assert_eq!(protected.code, ProtectedRepositoryErrorCode::BuiltIn);
        assert!(!protected.message.is_empty());
        assert!(db
            .repositories()
            .get(official.id)
            .await
            .expect("get")
            .is_some());
    }

    #[tokio::test]
    async fn set_enabled_command_rejects_built_in_disable_but_allows_enable() {
        let db = memory_db().await;
        let official = official(&db).await;

        let error = set_repository_enabled_record(&db, official.id, false)
            .await
            .expect_err("built-in disable is protected");
        let protected = match error {
            RepositoryMutationError::Protected(protected) => protected,
            other => panic!("expected typed protected error, got: {other:?}"),
        };
        assert_eq!(protected.code, ProtectedRepositoryErrorCode::BuiltIn);
        assert!(
            db.repositories()
                .get(official.id)
                .await
                .expect("get")
                .expect("present")
                .enabled
        );

        set_repository_enabled_record(&db, official.id, true)
            .await
            .expect("enabling the built-in is allowed");
    }

    #[tokio::test]
    async fn set_enabled_command_keeps_missing_error_as_a_plain_string() {
        let db = memory_db().await;
        let id = RepositoryId::new();
        let error = set_repository_enabled_record(&db, id, false)
            .await
            .expect_err("missing repository");
        assert_eq!(
            error,
            RepositoryMutationError::Message(RepositoryError::NotFound(id).to_string())
        );
    }

    #[tokio::test]
    async fn remove_command_still_removes_user_repository() {
        let db = memory_db().await;
        let repo = add_repository_record(
            &db,
            "Mine".to_owned(),
            RepositoryUrl::parse("https://example.com/removable").unwrap(),
        )
        .await
        .expect("add user repository");

        remove_repository_record(&db, repo.id)
            .await
            .expect("remove user repository");
        assert!(db.repositories().get(repo.id).await.expect("get").is_none());
        assert!(db
            .repositories()
            .get(official(&db).await.id)
            .await
            .expect("official get")
            .is_some());
    }

    #[test]
    fn mutation_error_serializes_typed_protected_and_plain_unrelated_shapes() {
        let protected = RepositoryMutationError::from(RepositoryError::ProtectedBuiltIn);
        assert_eq!(
            serde_json::to_value(&protected).expect("serialize protected"),
            serde_json::json!({
                "code": "built_in",
                "message": RepositoryError::ProtectedBuiltIn.to_string(),
            })
        );

        let duplicate = RepositoryError::DuplicateUrl("https://example.com/repo".to_owned());
        let plain = RepositoryMutationError::from(duplicate);
        assert_eq!(
            serde_json::to_value(&plain).expect("serialize plain"),
            serde_json::json!(
                RepositoryError::DuplicateUrl("https://example.com/repo".to_owned()).to_string()
            ),
            "unrelated errors keep the exact previous string shape"
        );
    }

    #[tokio::test]
    async fn mutation_commands_protect_official_through_the_tauri_boundary() {
        use tauri::Manager;

        let db = memory_db().await;
        let official = official(&db).await;
        let app = tauri::test::mock_app();
        app.manage(db);

        let remove_error = remove_repository(app.state::<gr_db::Database>(), official.id)
            .await
            .expect_err("built-in remove is protected");
        assert!(matches!(
            remove_error,
            RepositoryMutationError::Protected(_)
        ));

        let disable_error =
            set_repository_enabled(app.state::<gr_db::Database>(), official.id, false)
                .await
                .expect_err("built-in disable is protected");
        assert!(matches!(
            disable_error,
            RepositoryMutationError::Protected(_)
        ));

        // Unrelated failures keep the previous plain-string shape.
        let missing =
            set_repository_enabled(app.state::<gr_db::Database>(), RepositoryId::new(), false)
                .await
                .expect_err("missing repository");
        assert!(matches!(missing, RepositoryMutationError::Message(_)));

        set_repository_enabled(app.state::<gr_db::Database>(), official.id, true)
            .await
            .expect("enabling the built-in is allowed");
    }
}
