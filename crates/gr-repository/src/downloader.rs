use std::path::Path;

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Client;
use tokio::io::AsyncWriteExt;

use gr_core::{ArtifactDownloader, ProgressCallback, RepositoryError};

/// Streams a remote artifact to a local file. The response body is written in
/// chunks (never buffered whole — artifacts may be multi-GB) while a blake3 hash
/// is computed in the same pass; the hex digest is returned for integrity
/// verification by the caller.
#[derive(Debug, Clone)]
pub struct ReqwestArtifactDownloader {
    client: Client,
}

impl ReqwestArtifactDownloader {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

fn http_error(e: reqwest::Error) -> RepositoryError {
    RepositoryError::Http(e.to_string())
}

#[async_trait]
impl ArtifactDownloader for ReqwestArtifactDownloader {
    #[tracing::instrument(skip(self, progress), fields(url = url))]
    async fn download_to(
        &self,
        url: &str,
        dest: &Path,
        progress: &ProgressCallback<'_>,
    ) -> Result<String, RepositoryError> {
        let io_error = |e: std::io::Error| RepositoryError::Io {
            path: dest.to_path_buf(),
            source: e,
        };

        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(http_error)?
            .error_for_status()
            .map_err(http_error)?;

        let total = response.content_length();
        let mut file = tokio::fs::File::create(dest).await.map_err(io_error)?;
        let mut hasher = blake3::Hasher::new();
        let mut downloaded: u64 = 0;
        let mut stream = response.bytes_stream();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(http_error)?;
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(io_error)?;
            downloaded += chunk.len() as u64;
            progress(downloaded, total);
        }

        file.flush().await.map_err(io_error)?;
        let checksum = hasher.finalize().to_hex().to_string();
        tracing::debug!(bytes = downloaded, %checksum, "downloaded artifact");
        Ok(checksum)
    }
}
