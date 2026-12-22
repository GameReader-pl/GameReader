use std::path::Path;

use async_trait::async_trait;

use super::repository_error::RepositoryError;

/// Reports download progress: `(downloaded_bytes, total_bytes)`. `total` is
/// `None` when the server does not advertise a content length.
pub type ProgressCallback<'a> = dyn Fn(u64, Option<u64>) + Send + Sync + 'a;

/// Streams a remote artifact to a local path without buffering the whole body
/// in memory (artifacts may be multi-GB). Returns the blake3 hex digest computed
/// during the single streaming pass, so callers can verify integrity without
/// re-reading the file.
#[async_trait]
pub trait ArtifactDownloader: Send + Sync {
    /// Downloads `url` to `dest`, calling `progress` periodically. Returns
    /// the blake3 hex digest of the streamed bytes.
    async fn download_to(
        &self,
        url: &str,
        dest: &Path,
        progress: &ProgressCallback<'_>,
    ) -> Result<String, RepositoryError>;
}
