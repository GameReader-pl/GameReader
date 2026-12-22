//! End-to-end pipeline test for the repository feature: a live (mock) HTTPS
//! source -> fetch over reqwest -> cache in SQLite -> browse via query_discover,
//! plus a streaming artifact download with checksum verification. This wires the
//! two adapters (`gr-repository` HTTP + `gr-db` store) exactly as the Tauri
//! command layer does, without needing a GUI.

use std::io::Write;

use gr_core::{
    ArtifactDownloader, CatalogFetcher, CatalogQuery, ContentType, Repository, RepositoryId,
    RepositoryUrl, SortDir, SortField,
};
use gr_db::Database;
use gr_library::VoicePackLibrary;
use gr_repository::{ReqwestArtifactDownloader, ReqwestCatalogFetcher};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn mount_json(server: &MockServer, p: &str, body: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// Builds a real (not just checksummed) pack `.zip` in memory: a `manifest.json`
/// at the given version plus a minimal `preset.json`, so `import_downloaded_zip`
/// (which parses the manifest and extracts embeds) accepts it. Unlike the
/// other pipeline test, this one imports the downloaded artifact — the update
/// flow's `VoicePackLibrary::remove` + re-`import_downloaded_zip` sequence
/// only makes sense against installs that actually made it into `voice_packs`.
fn build_pack_zip(version: &str) -> Vec<u8> {
    let manifest = serde_json::json!({
        "id": "11111111-2222-3333-4444-555555555555",
        "name": "RDR2 Polski Lektor",
        "version": version,
        "author": "vux",
        "tts_engine": "ElevenLabs",
        "locale": "pl-PL",
        "has_preset": true,
    });
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut buf);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
        .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    let mut preset = gr_core::Preset::default();
    preset.rois[0].name = format!("preset-{version}");
    zip.write_all(&serde_json::to_vec(&preset).unwrap())
        .unwrap();
    zip.finish().unwrap();
    buf.into_inner()
}

#[tokio::test]
async fn fetch_cache_browse_and_download_pipeline() {
    // --- A repository serving the root index.json + a downloadable artifact ---
    let server = MockServer::start().await;
    let payload = b"a tiny voice pack zip".to_vec();
    let checksum = blake3::hash(&payload).to_hex().to_string();

    mount_json(
        &server,
        "/index.json",
        serde_json::json!({
            "schema_version": "1.0.0",
            "generated_at": "2026-07-02T22:10:01Z",
            "voice_packs": [{
                "id": "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a",
                "name": "RDR2 Polski Lektor",
                "version": "1.0.0",
                "tts_engine": "ElevenLabs",
                "download_url": format!("{}/pack.zip", server.uri()),
                "file_size_bytes": payload.len(),
                "checksum": checksum,
                "locale": "pl-PL",
                "has_preset": true,
                "has_plugin": true,
                "cover_url": format!("{}/cover.jpg", server.uri())
            }]
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/pack.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
        .mount(&server)
        .await;

    // --- Fetch the catalog over HTTP ---
    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());
    let catalog = fetcher.fetch(&url).await.expect("fetch catalog");
    assert_eq!(catalog.voice_packs.len(), 1);

    // --- Cache it under a repository ---
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::open(dir.path()).await.expect("open");
    db.migrate().await.expect("migrate");

    let repo = Repository {
        id: RepositoryId::new(),
        name: "Main".to_owned(),
        url,
        added_at: "2026-06-27T10:00:00Z".to_owned(),
        last_refreshed_at: None,
        enabled: true,
        built_in: false,
    };
    let store = db.repositories();
    store.add(&repo).await.expect("add repo");
    store
        .replace_catalog(repo.id, &catalog)
        .await
        .expect("cache catalog");

    // --- Browse via the paginated feed ---
    let page = store
        .query_discover(&CatalogQuery {
            content_type: ContentType::VoicePacks,
            repository_ids: vec![repo.id],
            search: None,
            sort: SortField::Title,
            sort_dir: SortDir::Asc,
            limit: 50,
            offset: 0,
        })
        .await
        .expect("query");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "RDR2 Polski Lektor");
    assert!(!page.items[0].installed);
    // The catalog advertises the pack's embedded capabilities before install.
    assert!(page.items[0].has_preset);
    assert!(page.items[0].has_plugin);
    assert!(page.items[0].cover_url.is_some());

    // --- Download the artifact and verify the integrity checksum matches ---
    let entry = store
        .voice_pack_entry(repo.id, *page.items[0].entry_id.as_ref().unwrap())
        .await
        .expect("entry")
        .expect("present");
    let downloader = ReqwestArtifactDownloader::new(reqwest::Client::new());
    let dest = dir.path().join("pack.zip");
    let downloaded_checksum = downloader
        .download_to(&entry.meta.download_url, &dest, &|_d, _t| {})
        .await
        .expect("download");
    assert_eq!(downloaded_checksum, entry.meta.checksum);
    assert_eq!(std::fs::read(&dest).unwrap(), payload);
}

/// End-to-end coverage of the sequence `update_voice_pack_entry` performs:
/// install v1.0.0, let the repository refresh land v1.1.0, then download +
/// swap the installed pack for the newer one. Exercises the same primitives
/// the command calls (`ArtifactDownloader::download_to`,
/// `VoicePackLibrary::remove`, `VoicePackLibrary::import_downloaded_zip`,
/// `RepositoryStore::record_voice_pack_install`) without needing a Tauri
/// `AppHandle`, matching this file's existing convention of driving the
/// adapters directly rather than the `#[tauri::command]` wrapper.
#[tokio::test]
async fn update_pipeline_swaps_installed_pack_for_the_newer_version() {
    let server = MockServer::start().await;
    let v1_payload = build_pack_zip("1.0.0");
    let v2_payload = build_pack_zip("1.1.0");
    let v1_checksum = blake3::hash(&v1_payload).to_hex().to_string();
    let v2_checksum = blake3::hash(&v2_payload).to_hex().to_string();
    let entry_id = "d9dced1e-9f65-47cb-b5f5-e24c6e407b4a";
    let entry_uuid: Uuid = entry_id.parse().unwrap();

    // The two catalog generations below differ only in version, download
    // URL, checksum and size — everything else is fixed fixture data.
    fn index_body(
        entry_id: &str,
        version: &str,
        download_url: String,
        size: usize,
        checksum: &str,
        cover_url: String,
        generated_at: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "schema_version": "1.0.0",
            "generated_at": generated_at,
            "voice_packs": [{
                "id": entry_id,
                "name": "RDR2 Polski Lektor",
                "version": version,
                "tts_engine": "ElevenLabs",
                "download_url": download_url,
                "file_size_bytes": size,
                "checksum": checksum,
                "has_preset": true,
                "has_plugin": true,
                "cover_url": cover_url
            }]
        })
    }

    mount_json(
        &server,
        "/index.json",
        index_body(
            entry_id,
            "1.0.0",
            format!("{}/pack-v1.zip", server.uri()),
            v1_payload.len(),
            &v1_checksum,
            format!("{}/cover.jpg", server.uri()),
            "2026-07-02T22:10:01Z",
        ),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/pack-v1.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v1_payload.clone()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/pack-v2.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v2_payload.clone()))
        .mount(&server)
        .await;

    let fetcher = ReqwestCatalogFetcher::new(reqwest::Client::new());
    let downloader = ReqwestArtifactDownloader::new(reqwest::Client::new());
    let url = RepositoryUrl::from_trusted(server.uri());

    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::open(dir.path()).await.expect("open");
    db.migrate().await.expect("migrate");
    let repo = Repository {
        id: RepositoryId::new(),
        name: "Main".to_owned(),
        url: url.clone(),
        added_at: "2026-06-27T10:00:00Z".to_owned(),
        last_refreshed_at: None,
        enabled: true,
        built_in: false,
    };
    let store = db.repositories();
    store.add(&repo).await.expect("add repo");

    // --- Install v1.0.0 ---
    let catalog = fetcher.fetch(&repo.url).await.expect("fetch v1");
    store
        .replace_catalog(repo.id, &catalog)
        .await
        .expect("cache v1");
    let entry = store
        .voice_pack_entry(repo.id, entry_uuid)
        .await
        .expect("entry")
        .expect("present");
    let lib = VoicePackLibrary::new(dir.path(), db.voice_packs());
    let dl_v1 = dir.path().join("dl-v1.zip");
    let checksum = downloader
        .download_to(&entry.meta.download_url, &dl_v1, &|_d, _t| {})
        .await
        .expect("download v1");
    let rel_v1 = format!("library/{}/voice-packs/{entry_id}/pack.zip", repo.id);
    let old_pack = lib
        .import_downloaded_zip(&dl_v1, &rel_v1, &checksum)
        .await
        .expect("import v1");
    let identity = gr_core::PackIdentity::from_pack(old_pack.manifest_id, old_pack.id);
    let custom_preset = gr_core::Preset::default();
    db.pack_overrides()
        .save(
            identity,
            gr_core::PackOverrides {
                preset: Some(custom_preset.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    store
        .record_voice_pack_install(repo.id, entry_uuid, old_pack.id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    let page = store
        .query_discover(&vp_query(repo.id))
        .await
        .expect("query after install");
    assert!(page.items[0].installed);
    assert!(!page.items[0].update_available);

    // --- A refresh republishes the same entry at 1.1.0. Served from a
    // distinct `/v2` path (rather than re-mounting `/index.json`) so the
    // fetch is unambiguous regardless of wiremock's mock-priority rules for
    // two mocks matching the same route. ---
    mount_json(
        &server,
        "/v2/index.json",
        index_body(
            entry_id,
            "1.1.0",
            format!("{}/pack-v2.zip", server.uri()),
            v2_payload.len(),
            &v2_checksum,
            format!("{}/cover.jpg", server.uri()),
            "2026-07-03T09:00:00Z",
        ),
    )
    .await;
    let v2_url = RepositoryUrl::from_trusted(format!("{}/v2", server.uri()));
    let catalog_v2 = fetcher.fetch(&v2_url).await.expect("fetch v2");
    store
        .replace_catalog(repo.id, &catalog_v2)
        .await
        .expect("cache v2");

    let page = store
        .query_discover(&vp_query(repo.id))
        .await
        .expect("query after refresh");
    assert!(
        page.items[0].update_available,
        "installed 1.0.0 must trail the refreshed catalog's 1.1.0"
    );

    // --- Apply the update: download v2, drop the old install, import the new one ---
    let entry_v2 = store
        .voice_pack_entry(repo.id, entry_uuid)
        .await
        .expect("entry v2")
        .expect("present");
    let dl_v2 = dir.path().join("dl-v2.zip");
    let checksum_v2 = downloader
        .download_to(&entry_v2.meta.download_url, &dl_v2, &|_d, _t| {})
        .await
        .expect("download v2");
    lib.remove(old_pack.id).await.expect("remove old install");
    let new_pack = lib
        .import_downloaded_zip(&dl_v2, &rel_v1, &checksum_v2)
        .await
        .expect("import v2");
    assert_eq!(
        new_pack.preset.as_ref().unwrap().rois[0].name,
        "preset-1.1.0"
    );
    let new_identity = gr_core::PackIdentity::from_pack(new_pack.manifest_id, new_pack.id);
    assert_eq!(identity, new_identity);
    assert_eq!(
        db.pack_overrides().load(new_identity).await.unwrap().preset,
        None
    );

    // Reset's author read must ignore old row contents even though updates reuse the ZIP path.
    let mut restored = new_pack.clone();
    restored.preset = old_pack.preset.clone();
    gr_library::reload_pack_author_settings(dir.path(), &mut restored).unwrap();
    let overrides = db.pack_overrides().load(new_identity).await.unwrap();
    assert!(overrides.is_empty());
    assert_eq!(overrides.preset.or(restored.preset), new_pack.preset);
    store
        .record_voice_pack_install(repo.id, entry_uuid, new_pack.id, "2026-07-03T09:05:00Z")
        .await
        .expect("record update");

    let page = store
        .query_discover(&vp_query(repo.id))
        .await
        .expect("query after update");
    assert_eq!(page.total, 1);
    assert!(page.items[0].installed);
    assert!(!page.items[0].update_available);
    assert_eq!(
        store
            .voice_pack_install(repo.id, entry_uuid)
            .await
            .expect("ledger"),
        Some(new_pack.id)
    );
    // The old pack's row and files are gone; the new one's are in place.
    assert!(db
        .voice_packs()
        .find_by_id(old_pack.id)
        .await
        .expect("find old")
        .is_none());
    assert_eq!(
        std::fs::read(dir.path().join(&rel_v1)).expect("new zip on disk"),
        v2_payload
    );
}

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
