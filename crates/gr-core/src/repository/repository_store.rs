use async_trait::async_trait;
use uuid::Uuid;

use crate::VoicePackId;

use super::catalog_query::{CatalogItemView, CatalogPage, CatalogQuery};
use super::entry::{RepositoryCatalog, VoicePackEntry};
use super::library_query::LibraryQuery;
use super::repository::Repository;
use super::repository_error::RepositoryError;
use super::repository_id::RepositoryId;

/// Persistence port for repositories: the repository list, their cached catalogs,
/// and the per-repository voice-pack install ledger. Everything is scoped by
/// `(repository_id, entry_id)` so the same catalog UUID under different
/// repositories stays independent.
#[async_trait]
pub trait RepositoryStore: Send + Sync {
    // --- Repository management ---
    /// Lists every added repository.
    async fn list(&self) -> Result<Vec<Repository>, RepositoryError>;
    /// Returns the repository with this id, or `None`.
    async fn get(&self, id: RepositoryId) -> Result<Option<Repository>, RepositoryError>;
    /// Inserts a repository row. A duplicate normalized URL — including an
    /// equivalent spelling of the official root URL — is rejected with
    /// [`RepositoryError::DuplicateUrl`].
    async fn add(&self, repository: &Repository) -> Result<(), RepositoryError>;
    /// Removes the repository and its cached catalog + install ledger.
    /// Returns `true` when a row was actually removed. Built-in repositories
    /// are protected and return [`RepositoryError::ProtectedBuiltIn`].
    async fn remove(&self, id: RepositoryId) -> Result<bool, RepositoryError>;

    /// Enables or disables a repository. Returns `true` when the repository exists.
    /// Disabling a built-in repository returns
    /// [`RepositoryError::ProtectedBuiltIn`]; enabling one is allowed.
    async fn set_enabled(&self, id: RepositoryId, enabled: bool) -> Result<bool, RepositoryError>;

    // --- Cached catalog ---
    /// Atomically replaces all cached entries for a repository.
    async fn replace_catalog(
        &self,
        repository_id: RepositoryId,
        catalog: &RepositoryCatalog,
    ) -> Result<(), RepositoryError>;
    /// Updates the `last_refreshed_at` field of the repository.
    async fn set_last_refreshed(
        &self,
        repository_id: RepositoryId,
        timestamp: &str,
    ) -> Result<(), RepositoryError>;

    /// Discover feed: the cached catalogs of enabled repositories, filtered,
    /// sorted and paginated, with install and update state derived from the
    /// install ledger and the installed packs at read time.
    async fn query_discover(&self, query: &CatalogQuery) -> Result<CatalogPage, RepositoryError>;

    /// "Moja Biblioteka" feed: every installed voice pack, enriched with
    /// update info from the cached catalog entry it was installed from, when
    /// one still exists.
    async fn list_library(
        &self,
        query: &LibraryQuery,
    ) -> Result<Vec<CatalogItemView>, RepositoryError>;

    // --- Single cached entry lookup (install needs download_url/checksum/size) ---
    /// Fetches a single cached catalog entry by `(repository_id, entry_id)`.
    /// Used by the install flow to recover `download_url` / `checksum` /
    /// `file_size_bytes` after a successful fetch.
    async fn voice_pack_entry(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackEntry>, RepositoryError>;

    // --- Install ledger ---
    /// Records that the catalog entry `entry_id` from `repository_id` was
    /// installed as the local pack `voice_pack_id`.
    async fn record_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
        voice_pack_id: VoicePackId,
        installed_at: &str,
    ) -> Result<(), RepositoryError>;
    /// Returns the local [`VoicePackId`] this entry was last installed as,
    /// or `None` if never installed.
    async fn voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackId>, RepositoryError>;
    /// Drops the install ledger row. Returns `true` when a row was removed.
    async fn remove_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<bool, RepositoryError>;
    /// Number of ledger rows (across all repositories) referencing a local pack;
    /// used to decide whether the on-disk pack can be deleted on uninstall.
    async fn count_installs_for_pack(
        &self,
        voice_pack_id: VoicePackId,
    ) -> Result<u32, RepositoryError>;
}
