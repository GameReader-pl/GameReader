mod artifact_downloader;
mod catalog_fetcher;
mod catalog_query;
mod entry;
mod library_query;
mod plugin_arch;
// The `Repository` aggregate lives in its own file named after the type.
#[allow(clippy::module_inception)]
mod repository;
mod repository_error;
mod repository_id;
mod repository_store;
mod repository_url;
mod sort;

pub use artifact_downloader::{ArtifactDownloader, ProgressCallback};
pub use catalog_fetcher::CatalogFetcher;
pub use catalog_query::{CatalogItemView, CatalogPage, CatalogQuery, CatalogSource, ContentType};
pub use entry::{
    CatalogIndex, EntryMeta, RepositoryCatalog, RootIndex, VoicePackEntry, SUPPORTED_SCHEMA_MAJOR,
};
pub use library_query::LibraryQuery;
pub use plugin_arch::PluginArch;
pub use repository::{
    is_official_repository_url, Repository, OFFICIAL_REPOSITORY_NAME, OFFICIAL_REPOSITORY_URL,
};
pub use repository_error::RepositoryError;
pub use repository_id::RepositoryId;
pub use repository_store::RepositoryStore;
pub use repository_url::{RepositoryUrl, RepositoryUrlError};
pub use sort::{SortDir, SortField};
