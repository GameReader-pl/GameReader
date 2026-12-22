use async_trait::async_trait;

use super::entry::RepositoryCatalog;
use super::repository_error::RepositoryError;
use super::repository_url::RepositoryUrl;

/// Fetches and parses a repository's single root `index.json` over HTTPS.
#[async_trait]
pub trait CatalogFetcher: Send + Sync {
    /// Fetches the catalog advertised by `url`. Returns the parsed
    /// [`RepositoryCatalog`] or a [`RepositoryError`] (HTTP / parse /
    /// schema-mismatch).
    async fn fetch(&self, url: &RepositoryUrl) -> Result<RepositoryCatalog, RepositoryError>;
}
