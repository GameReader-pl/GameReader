use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Client;

use gr_core::{CatalogFetcher, RepositoryCatalog, RepositoryError, RepositoryUrl, RootIndex};

/// Hard cap on a repository's `index.json` body, enforced against both the
/// advertised `Content-Length` and the actual bytes streamed. A repository is
/// an untrusted third party — without a cap a malicious/compromised one could
/// serve a multi-hundred-MB body and exhaust memory during a routine refresh.
/// 16 MiB comfortably covers tens of thousands of catalog entries.
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;

/// Hard cap on the number of entries a single index may declare, checked
/// after parsing. Bounds how much the parsed catalog can bloat the local
/// catalog DB even from a body that stays under [`MAX_INDEX_BYTES`].
const MAX_INDEX_ENTRIES: usize = 20_000;

/// Fetches a repository's single root `index.json` over HTTPS and parses it
/// into a `RepositoryCatalog`.
///
/// A missing, unreachable, malformed, schema-incompatible, or oversized
/// `/index.json` surfaces as a `RepositoryError`. Hosts that still advertise
/// the legacy per-section index files (`/voice-packs/index.json`, …) are not
/// supported by this build — a refresh against them returns an error.
#[derive(Debug, Clone)]
pub struct ReqwestCatalogFetcher {
    client: Client,
}

impl ReqwestCatalogFetcher {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

fn http_error(e: reqwest::Error) -> RepositoryError {
    RepositoryError::Http(e.to_string())
}

#[async_trait]
impl CatalogFetcher for ReqwestCatalogFetcher {
    #[tracing::instrument(skip(self), fields(url = url.as_str()))]
    async fn fetch(&self, url: &RepositoryUrl) -> Result<RepositoryCatalog, RepositoryError> {
        let index_url = url.index_url();
        let response = self
            .client
            .get(&index_url)
            .send()
            .await
            .map_err(http_error)?
            .error_for_status()
            .map_err(http_error)?;
        if let Some(len) = response.content_length() {
            if len > MAX_INDEX_BYTES {
                return Err(RepositoryError::Parse(format!(
                    "{index_url}: index body ({len} bytes advertised) exceeds the {MAX_INDEX_BYTES} byte cap"
                )));
            }
        }
        // The cap check above bounds the advertised length, so it is safe to
        // reserve on it — this is the up-front reservation `Response::bytes`
        // would have done before the streaming cap replaced it.
        let mut bytes = Vec::with_capacity(
            response.content_length().unwrap_or(0).min(MAX_INDEX_BYTES) as usize,
        );
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(http_error)?;
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 > MAX_INDEX_BYTES {
                return Err(RepositoryError::Parse(format!(
                    "{index_url}: index body exceeds the {MAX_INDEX_BYTES} byte cap"
                )));
            }
        }
        let index: RootIndex = serde_json::from_slice(&bytes)
            .map_err(|e| RepositoryError::Parse(format!("{index_url}: {e}")))?;
        index.ensure_compatible()?;
        if index.voice_packs.len() > MAX_INDEX_ENTRIES {
            return Err(RepositoryError::Parse(format!(
                "{index_url}: index declares {} entries, exceeding the {MAX_INDEX_ENTRIES} entry cap",
                index.voice_packs.len()
            )));
        }
        let catalog = index.into_catalog();
        tracing::debug!(voice_packs = catalog.voice_packs.len(), "fetched catalog");
        Ok(catalog)
    }
}
