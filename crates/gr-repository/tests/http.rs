use gr_core::{ArtifactDownloader, CatalogFetcher, RepositoryError, RepositoryUrl};
use gr_repository::{ReqwestArtifactDownloader, ReqwestCatalogFetcher};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn root_index(voice_packs: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "schema_version": "1.0.0",
        "generated_at": "2026-07-02T22:10:01Z",
        "voice_packs": voice_packs
    })
}

fn voice_pack_entry() -> serde_json::Value {
    serde_json::json!({
        "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
        "name": "RDR2 Polski Lektor",
        "version": "1.0.0",
        "tts_engine": "ElevenLabs",
        "download_url": "https://example.com/pack.zip",
        "file_size_bytes": 1234,
        "checksum": "deadbeef",
        "has_preset": true,
        "locale": "pl-PL",
        "cover_url": "https://example.com/cover.jpg"
    })
}

async fn mount_index(server: &MockServer, p: &str, body: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn fetches_and_parses_root() {
    let server = MockServer::start().await;
    mount_index(
        &server,
        "/index.json",
        root_index(serde_json::json!([voice_pack_entry()])),
    )
    .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let catalog = fetcher.fetch(&url).await.expect("fetch");

    assert_eq!(catalog.voice_packs.len(), 1);
    assert_eq!(
        catalog.voice_packs[0].meta.name.as_str(),
        "RDR2 Polski Lektor"
    );
    assert!(catalog.voice_packs[0].has_preset);
}

#[tokio::test]
async fn partial_repo_refreshes_when_sections_absent() {
    // Only `voice_packs` is present. A missing section defaults to an empty
    // Vec, so the fetch succeeds.
    let server = MockServer::start().await;
    mount_index(
        &server,
        "/index.json",
        serde_json::json!({
            "schema_version": "1.0.0",
            "voice_packs": [voice_pack_entry()]
        }),
    )
    .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let catalog = fetcher.fetch(&url).await.expect("fetch");

    assert_eq!(catalog.voice_packs.len(), 1);
}

#[tokio::test]
async fn rejects_incompatible_schema() {
    let server = MockServer::start().await;
    mount_index(
        &server,
        "/index.json",
        serde_json::json!({
            "schema_version": "2.0.0",
            "voice_packs": []
        }),
    )
    .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let err = fetcher.fetch(&url).await.expect_err("should reject");
    assert!(
        matches!(err, RepositoryError::UnsupportedSchemaVersion { .. }),
        "got {err:?}"
    );
}

#[tokio::test]
async fn rejects_malformed_json() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let err = fetcher.fetch(&url).await.expect_err("should reject");
    assert!(matches!(err, RepositoryError::Parse(_)), "got {err:?}");
}

#[tokio::test]
async fn rejects_index_body_over_the_byte_cap() {
    // A malicious/compromised repository could serve a huge index to exhaust
    // memory during a routine refresh; the fetcher must reject it before
    // buffering the whole body.
    let server = MockServer::start().await;
    let mut body = root_index(serde_json::json!([]));
    body["padding"] = serde_json::json!("x".repeat(17 * 1024 * 1024));
    mount_index(&server, "/index.json", body).await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let err = fetcher.fetch(&url).await.expect_err("should reject");
    assert!(matches!(err, RepositoryError::Parse(_)), "got {err:?}");
}

#[tokio::test]
async fn rejects_index_over_the_entry_cap() {
    let server = MockServer::start().await;
    let entries: Vec<_> = (0..20_001u32)
        .map(|i| {
            let mut entry = voice_pack_entry();
            entry["id"] = serde_json::json!(format!("d9dced1e-9f65-47cb-b5f5-{i:012x}"));
            entry
        })
        .collect();
    mount_index(
        &server,
        "/index.json",
        root_index(serde_json::json!(entries)),
    )
    .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let err = fetcher.fetch(&url).await.expect_err("should reject");
    assert!(matches!(err, RepositoryError::Parse(_)), "got {err:?}");
}

#[tokio::test]
async fn rejects_missing_index() {
    let server = MockServer::start().await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let err = fetcher.fetch(&url).await.expect_err("should reject");
    assert!(matches!(err, RepositoryError::Http(_)), "got {err:?}");
}

#[tokio::test]
async fn downloads_streaming_and_returns_blake3() {
    let server = MockServer::start().await;
    let payload = b"hello voice pack payload".to_vec();
    let expected = blake3::hash(&payload).to_hex().to_string();

    Mock::given(method("GET"))
        .and(path("/pack.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
        .mount(&server)
        .await;

    let downloader = ReqwestArtifactDownloader::new(reqwest::Client::new());
    let dir = tempfile::tempdir().expect("tempdir");
    let dest = dir.path().join("pack.zip");

    let last_progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let progress = {
        let last_progress = std::sync::Arc::clone(&last_progress);
        move |downloaded: u64, _total: Option<u64>| {
            last_progress.store(downloaded, std::sync::atomic::Ordering::SeqCst);
        }
    };

    let checksum = downloader
        .download_to(&format!("{}/pack.zip", server.uri()), &dest, &progress)
        .await
        .expect("download");

    assert_eq!(checksum, expected);
    let written = std::fs::read(&dest).expect("read file");
    assert_eq!(written, payload);
    assert_eq!(
        last_progress.load(std::sync::atomic::Ordering::SeqCst),
        payload.len() as u64
    );
}
