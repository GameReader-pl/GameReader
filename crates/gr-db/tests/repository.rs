use gr_core::{
    is_official_repository_url, CatalogItemView, CatalogQuery, CatalogSource, ContentType,
    EmbeddedPlugin, EntryMeta, LibraryQuery, Name, PluginArch, Repository, RepositoryCatalog,
    RepositoryError, RepositoryId, RepositoryStore as RepositoryStoreTrait, RepositoryUrl, SortDir,
    SortField, TtsEngine, Version, VoicePack, VoicePackEntry, VoicePackId,
    OFFICIAL_REPOSITORY_NAME, OFFICIAL_REPOSITORY_URL,
};
use gr_db::{Collection, Database};
use uuid::Uuid;

async fn fresh_db() -> Database {
    Database::open_memory().await.expect("open")
}

/// Returns the one official repository and fails if the seed/adoption produced
/// a duplicate.
async fn only_official(db: &Database) -> Repository {
    let mut officials = db
        .repositories()
        .list()
        .await
        .expect("list repositories")
        .into_iter()
        .filter(|repository| is_official_repository_url(repository.url.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        officials.len(),
        1,
        "exactly one official repository expected"
    );
    officials.pop().expect("official repository")
}

fn repo(name: &str, url: &str) -> Repository {
    Repository {
        id: RepositoryId::new(),
        name: name.to_owned(),
        url: RepositoryUrl::parse(url).expect("url"),
        added_at: "2026-06-27T10:00:00Z".to_owned(),
        last_refreshed_at: None,
        enabled: true,
        built_in: false,
    }
}

fn meta(id: Uuid, name: &str) -> EntryMeta {
    EntryMeta {
        id,
        name: Name::new(name),
        version: Version::parse("1.0.0").unwrap(),
        download_url: "https://example.com/artifact".to_owned(),
        file_size_bytes: 1024,
        checksum: "deadbeef".to_owned(),
        description: Some("desc".to_owned()),
        published_at: None,
        min_app_version: None,
    }
}

fn voice_pack_entry(id: Uuid, name: &str) -> VoicePackEntry {
    VoicePackEntry {
        meta: meta(id, name),
        tts_engine: TtsEngine::new("ElevenLabs"),
        author: Some("author".to_owned()),
        locale: Some("pl-PL".to_owned()),
        tts_voice: Some("Brian".to_owned()),
        has_preset: true,
        has_plugin: false,
        cover_url: "https://example.com/cover.jpg".to_owned(),
        requirements: Vec::new(),
    }
}

fn catalog_with_vp(entry: VoicePackEntry) -> RepositoryCatalog {
    RepositoryCatalog {
        voice_packs: vec![entry],
    }
}

fn sample_pack(id: VoicePackId, name: &str, checksum: &str) -> VoicePack {
    sample_pack_at(
        id,
        name,
        checksum,
        format!("library/local/voice-packs/{id}/pack.zip"),
    )
}

/// Like `sample_pack`, but with a caller-chosen `file_path` — needed to mimic
/// a repository install, which lays its file under `library/<repo>/...`
/// rather than the `library/local/...` prefix `import_zip` uses.
fn sample_pack_at(id: VoicePackId, name: &str, checksum: &str, file_path: String) -> VoicePack {
    VoicePack {
        id,
        manifest_id: *VoicePackId::new().as_uuid(),
        name: Name::new(name),
        version: Version::parse("1.0.0").unwrap(),
        author: "author".to_owned(),
        tts_engine: TtsEngine::new("ElevenLabs"),
        zip_size_bytes: 1024,
        checksum: checksum.to_owned(),
        file_path,
        settings: None,
        preset: None,
        plugin: None,
        cover_path: None,
        description: None,
        locale: None,
        tts_voice: None,
        requirements: vec![],
        subtitle_language: None,
    }
}

/// Inserts a repository-install-shaped `VoicePack` row at `version` and
/// records it in the install ledger for `(repository_id, entry_id)`. Shared
/// setup for the update-detection tests, which only vary the pack's version,
/// checksum and install timestamp around this fixed shape.
async fn install_pack_at(
    db: &Database,
    repository_id: RepositoryId,
    entry_id: Uuid,
    pack_id: VoicePackId,
    checksum: &str,
    version: &str,
    installed_at: &str,
) {
    let pack = VoicePack {
        version: Version::parse(version).unwrap(),
        ..sample_pack_at(
            pack_id,
            "Pack",
            checksum,
            format!("library/{repository_id}/voice-packs/{entry_id}/pack.zip"),
        )
    };
    db.voice_packs().insert(&pack).await.expect("insert pack");
    db.repositories()
        .record_voice_pack_install(repository_id, entry_id, pack_id, installed_at)
        .await
        .expect("record install");
}

fn vp_query() -> CatalogQuery {
    CatalogQuery {
        content_type: ContentType::VoicePacks,
        repository_ids: Vec::new(),
        search: None,
        sort: SortField::Title,
        sort_dir: SortDir::Asc,
        limit: 50,
        offset: 0,
    }
}

fn lib_query() -> LibraryQuery {
    LibraryQuery {
        repository_ids: Vec::new(),
        search: None,
        sort: SortField::Title,
        sort_dir: SortDir::Asc,
    }
}

async fn library(db: &Database) -> Vec<CatalogItemView> {
    db.repositories()
        .list_library(&lib_query())
        .await
        .expect("list library")
}

#[tokio::test]
async fn publication_sort_is_chronological_deterministic_and_precedes_pagination() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/publication-sort");
    store.add(&r).await.unwrap();
    let other = repo("Other", "https://example.com/publication-other");
    store.add(&other).await.unwrap();
    let dates = [
        ("Old", Some("2026-01-01T00:00:00Z")),
        ("Same", Some("2026-10-01T23:00:00-02:00")),
        ("Same", Some("2026-10-02T01:00:00Z")),
        ("Missing", None),
        ("Invalid", Some("not-a-date")),
        ("Malformed", Some("2026-02-30T00:00:00Z")),
    ];
    let entries: Vec<_> = dates
        .iter()
        .enumerate()
        .map(|(index, (name, date))| {
            let mut entry = voice_pack_entry(Uuid::from_u128(index as u128 + 1), name);
            entry.meta.published_at = date.map(str::to_owned);
            entry
        })
        .collect();
    store
        .replace_catalog(
            r.id,
            &RepositoryCatalog {
                voice_packs: entries,
            },
        )
        .await
        .unwrap();
    store
        .replace_catalog(
            other.id,
            &catalog_with_vp(voice_pack_entry(Uuid::new_v4(), "Other")),
        )
        .await
        .unwrap();
    let local = sample_pack(VoicePackId::new(), "Local", "local-publication-sort");
    db.voice_packs().insert(&local).await.unwrap();
    let mut query = CatalogQuery {
        sort: SortField::PublishedAt,
        sort_dir: SortDir::Desc,
        limit: 2,
        ..vp_query()
    };
    let first = store.query_discover(&query).await.unwrap();
    assert_eq!(first.total, 7, "local imports never appear in Discover");
    assert_eq!(
        first
            .items
            .iter()
            .map(|i| i.entry_id.unwrap())
            .collect::<Vec<_>>(),
        vec![Uuid::from_u128(2), Uuid::from_u128(3)]
    );
    assert_eq!(
        first.items[0].published_at.as_deref(),
        Some("2026-10-01T23:00:00-02:00")
    );
    query.offset = 2;
    let second = store.query_discover(&query).await.unwrap();
    assert_eq!(second.items[0].name.as_str(), "Old");
    assert_eq!(second.items[1].name.as_str(), "Invalid");
    query.offset = 0;
    query.limit = 50;
    query.sort_dir = SortDir::Asc;
    let ascending = store.query_discover(&query).await.unwrap();
    assert_eq!(ascending.items[0].name.as_str(), "Old");
    let mine = library(&db).await;
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].name.as_str(), "Local");
    assert!(mine[0].published_at.is_none());
    query.repository_ids = vec![r.id];
    query.search = Some("Same".into());
    let filtered = store.query_discover(&query).await.unwrap();
    assert_eq!(filtered.total, 2);
    query.search = None;
    query.sort = SortField::Title;
    let alphabetical = store.query_discover(&query).await.unwrap();
    assert_eq!(
        alphabetical
            .items
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Invalid", "Malformed", "Missing", "Old", "Same", "Same"]
    );
}

#[tokio::test]
async fn repository_round_trips() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/repo");
    store.add(&r).await.expect("add");

    let listed = store.list().await.expect("list");
    assert_eq!(listed.len(), 2, "official seed + added user repository");
    let added = listed
        .iter()
        .find(|repository| repository.id == r.id)
        .expect("added repository listed");
    assert_eq!(added.url.as_str(), "https://example.com/repo");

    let got = store.get(r.id).await.expect("get").expect("present");
    assert_eq!(got.name, "Main");
    assert!(!got.built_in);

    assert!(store.remove(r.id).await.expect("remove"));
    let remaining = store.list().await.expect("list");
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].built_in);
}

#[tokio::test]
async fn repository_get_missing_returns_none() {
    let db = fresh_db().await;
    let store = db.repositories();
    let got = store.get(RepositoryId::new()).await.expect("get");
    assert!(got.is_none());
}

#[tokio::test]
async fn fresh_database_seeds_one_enabled_official_repository() {
    let db = fresh_db().await;
    let official = only_official(&db).await;
    assert_eq!(official.name, OFFICIAL_REPOSITORY_NAME);
    assert_eq!(official.url.as_str(), OFFICIAL_REPOSITORY_URL);
    assert!(official.enabled, "the official source starts enabled");
    assert!(official.built_in, "the official source is backend-owned");
    assert!(official.last_refreshed_at.is_none());
    assert!(!official.added_at.is_empty());
}

#[tokio::test]
async fn official_seed_is_idempotent_across_reopens() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (first_id, first_added_at) = {
        let db = Database::open(dir.path()).await.expect("open");
        let official = only_official(&db).await;
        db.close().await.expect("close");
        (official.id, official.added_at)
    };

    let db = Database::open(dir.path()).await.expect("reopen");
    let official = only_official(&db).await;
    assert_eq!(official.id, first_id, "reopen must not mint a second row");
    assert_eq!(official.added_at, first_added_at);
    db.close().await.expect("close");
}

#[tokio::test]
async fn legacy_disabled_official_row_is_adopted_without_losing_install_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let legacy_id = RepositoryId::new();
    let entry_id = Uuid::new_v4();
    let pack_id = VoicePackId::new();

    {
        let db = Database::open(dir.path()).await.expect("open");
        // Replace the fresh seed with a pre-upgrade row: equivalent root URL
        // with an uppercase host, explicit default port and trailing slash,
        // disabled, and no `built_in` field.
        let seeded = only_official(&db).await;
        db.fixture()
            .delete_document(Collection::Repositories, &seeded.id.to_string())
            .await
            .expect("remove fresh seed");
        db.fixture()
            .upsert_document(
                Collection::Repositories,
                &legacy_id.to_string(),
                serde_json::json!({
                    "name": "Stary official",
                    "url": "https://VOICEPACK.GAMEREADER.PL:443/",
                    "added_at": "2026-05-01T08:00:00Z",
                    "last_refreshed_at": null,
                    "enabled": false,
                }),
            )
            .await
            .expect("seed legacy official row");

        let store = db.repositories();
        store
            .replace_catalog(
                legacy_id,
                &catalog_with_vp(voice_pack_entry(entry_id, "Legacy official pack")),
            )
            .await
            .expect("cache catalog");
        store
            .record_voice_pack_install(legacy_id, entry_id, pack_id, "2026-05-02T09:00:00Z")
            .await
            .expect("record install");
        store
            .set_last_refreshed(legacy_id, "2026-05-03T10:00:00Z")
            .await
            .expect("stamp refresh");
        let pack = sample_pack_at(
            pack_id,
            "Legacy official pack",
            "official-seed-adoption-checksum",
            format!("library/{legacy_id}/voice-packs/{entry_id}/pack.zip"),
        );
        db.voice_packs().insert(&pack).await.expect("insert pack");
        db.close().await.expect("close");
    }

    let db = Database::open(dir.path()).await.expect("reopen upgrades");
    let official = only_official(&db).await;
    assert_eq!(official.id, legacy_id, "adoption keeps the existing id");
    assert_eq!(official.name, OFFICIAL_REPOSITORY_NAME);
    assert_eq!(official.url.as_str(), OFFICIAL_REPOSITORY_URL);
    assert!(official.enabled, "adoption re-enables the official source");
    assert!(official.built_in);
    assert_eq!(official.added_at, "2026-05-01T08:00:00Z");
    assert_eq!(
        official.last_refreshed_at.as_deref(),
        Some("2026-05-03T10:00:00Z"),
        "adoption keeps the refresh timestamp"
    );

    let store = db.repositories();
    assert!(
        store
            .voice_pack_entry(legacy_id, entry_id)
            .await
            .expect("cached entry")
            .is_some(),
        "adoption keeps the cached catalog"
    );
    assert_eq!(
        store
            .voice_pack_install(legacy_id, entry_id)
            .await
            .expect("ledger"),
        Some(pack_id),
        "adoption keeps the install ledger"
    );
    assert!(
        db.voice_packs()
            .find_by_id(pack_id)
            .await
            .expect("pack row")
            .is_some(),
        "adoption keeps the installed pack row/path"
    );

    assert!(matches!(
        store.set_enabled(legacy_id, false).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    assert!(matches!(
        store.remove(legacy_id).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    assert!(
        store
            .voice_pack_entry(legacy_id, entry_id)
            .await
            .expect("cached entry after rejected mutations")
            .is_some(),
        "rejected remove must not cascade the catalog away"
    );
    assert_eq!(
        store
            .voice_pack_install(legacy_id, entry_id)
            .await
            .expect("ledger after rejected mutations"),
        Some(pack_id),
        "rejected remove must not cascade the ledger away"
    );
    db.close().await.expect("close");

    let db = Database::open(dir.path()).await.expect("second reopen");
    let official = only_official(&db).await;
    assert_eq!(official.id, legacy_id);
    assert_eq!(
        db.repositories()
            .voice_pack_install(legacy_id, entry_id)
            .await
            .expect("ledger after second reopen"),
        Some(pack_id)
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn duplicate_official_url_add_is_rejected() {
    let db = fresh_db().await;
    let store = db.repositories();

    for url in [
        OFFICIAL_REPOSITORY_URL,
        "https://voicepack.gamereader.pl/",
        "https://VOICEPACK.GAMEREADER.PL",
        "https://voicepack.gamereader.pl:443",
        "https://VOICEPACK.GAMEREADER.PL:443/",
        "https://voicepack.gamereader.pl.",
    ] {
        let error = store
            .add(&repo("Duplicate official", url))
            .await
            .expect_err("duplicate official URL must be rejected");
        assert!(
            matches!(error, RepositoryError::DuplicateUrl(_)),
            "got: {error:?}"
        );
    }
    assert!(only_official(&db).await.built_in);
}

/// A profile upgraded from earlier builds can contain several rows for the
/// same official source: one canonical row plus old spellings with uppercase
/// hosts, explicit `:443` or trailing slashes. Startup keeps one row, re-keys
/// its catalog and install ledger into that survivor, and leaves every
/// installed pack row/file_path intact.
#[tokio::test]
async fn multiple_historical_official_rows_are_consolidated_without_losing_packs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let canonical_id = RepositoryId::new();
    let upper_id = RepositoryId::new();
    let slashed_id = RepositoryId::new();
    let entry_a = Uuid::new_v4();
    let entry_b = Uuid::new_v4();
    let entry_c = Uuid::new_v4();
    let pack_a = VoicePackId::new();
    let pack_b = VoicePackId::new();
    let pack_c = VoicePackId::new();
    let pack_d = VoicePackId::new();

    {
        let db = Database::open(dir.path()).await.expect("open");
        let seeded = only_official(&db).await;
        db.fixture()
            .delete_document(Collection::Repositories, &seeded.id.to_string())
            .await
            .expect("remove fresh seed");

        for (id, name, url, added_at, enabled) in [
            (
                canonical_id,
                "Canonical official",
                OFFICIAL_REPOSITORY_URL,
                "2026-06-02T00:00:00Z",
                false,
            ),
            (
                upper_id,
                "Upper official",
                "https://VOICEPACK.GAMEREADER.PL:443/",
                "2026-05-01T00:00:00Z",
                true,
            ),
            (
                slashed_id,
                "Slashed official",
                "https://voicepack.gamereader.pl///",
                "2026-05-02T00:00:00Z",
                true,
            ),
        ] {
            db.fixture()
                .upsert_document(
                    Collection::Repositories,
                    &id.to_string(),
                    serde_json::json!({
                        "name": name,
                        "url": url,
                        "added_at": added_at,
                        "last_refreshed_at": null,
                        "enabled": enabled,
                    }),
                )
                .await
                .expect("seed historical official row");
        }

        let store = db.repositories();
        store
            .replace_catalog(
                canonical_id,
                &catalog_with_vp(voice_pack_entry(entry_a, "Canonical A")),
            )
            .await
            .expect("canonical catalog");
        store
            .replace_catalog(
                upper_id,
                &catalog_with_vp(voice_pack_entry(entry_b, "Upper B")),
            )
            .await
            .expect("upper catalog");
        store
            .replace_catalog(
                slashed_id,
                &RepositoryCatalog {
                    voice_packs: vec![
                        voice_pack_entry(entry_a, "Slashed A"),
                        voice_pack_entry(entry_c, "Slashed C"),
                    ],
                },
            )
            .await
            .expect("slashed catalog");

        for (pack_id, name, checksum, repository_id, entry_id, file) in [
            (
                pack_a,
                "Canonical A",
                "official-alias-a",
                canonical_id,
                entry_a,
                "a.zip",
            ),
            (
                pack_b,
                "Upper B",
                "official-alias-b",
                upper_id,
                entry_b,
                "b.zip",
            ),
            (
                pack_c,
                "Slashed A",
                "official-alias-c",
                slashed_id,
                entry_a,
                "c.zip",
            ),
            (
                pack_d,
                "Slashed C",
                "official-alias-d",
                slashed_id,
                entry_c,
                "d.zip",
            ),
        ] {
            let pack = sample_pack_at(
                pack_id,
                name,
                checksum,
                format!("library/{repository_id}/voice-packs/{entry_id}/{file}"),
            );
            db.voice_packs().insert(&pack).await.expect("insert pack");
            store
                .record_voice_pack_install(repository_id, entry_id, pack_id, "2026-05-10T00:00:00Z")
                .await
                .expect("record install");
        }

        store
            .set_last_refreshed(canonical_id, "2026-06-03T00:00:00Z")
            .await
            .expect("canonical refresh timestamp");
        store
            .set_last_refreshed(upper_id, "2026-06-04T00:00:00Z")
            .await
            .expect("newer alias refresh timestamp");
        store
            .set_last_refreshed(slashed_id, "2026-06-01T00:00:00Z")
            .await
            .expect("older alias refresh timestamp");
        db.close().await.expect("close");
    }

    let db = Database::open(dir.path()).await.expect("reopen upgrades");
    let official = only_official(&db).await;
    assert_eq!(
        official.id, canonical_id,
        "the already canonical row survives"
    );
    assert_eq!(official.name, OFFICIAL_REPOSITORY_NAME);
    assert_eq!(official.url.as_str(), OFFICIAL_REPOSITORY_URL);
    assert!(official.enabled, "consolidation re-enables the source");
    assert!(official.built_in);
    assert_eq!(official.added_at, "2026-06-02T00:00:00Z");
    assert_eq!(
        official.last_refreshed_at.as_deref(),
        Some("2026-06-04T00:00:00Z"),
        "the newest alias refresh timestamp is preserved"
    );

    let store = db.repositories();
    let listed = store.list().await.expect("list");
    assert_eq!(listed.len(), 1, "alias repository rows are deleted");
    assert!(listed
        .iter()
        .all(|repository| repository.id == canonical_id));

    for (entry_id, expected_name) in [
        (entry_a, "Canonical A"),
        (entry_b, "Upper B"),
        (entry_c, "Slashed C"),
    ] {
        let entry = store
            .voice_pack_entry(canonical_id, entry_id)
            .await
            .expect("merged catalog lookup")
            .expect("merged catalog entry");
        assert_eq!(
            entry.meta.name.as_str(),
            expected_name,
            "survivor catalog entries win collisions"
        );
    }

    let page = store.query_discover(&vp_query()).await.expect("discover");
    assert_eq!(page.total, 3, "one active official catalog");
    assert!(page
        .items
        .iter()
        .all(|item| item.repository_id == Some(canonical_id)));

    assert_eq!(
        store
            .voice_pack_install(canonical_id, entry_a)
            .await
            .expect("merged ledger A"),
        Some(pack_a),
        "the survivor's ledger row wins a collision"
    );
    assert_eq!(
        store
            .voice_pack_install(canonical_id, entry_b)
            .await
            .expect("merged ledger B"),
        Some(pack_b)
    );
    assert_eq!(
        store
            .voice_pack_install(canonical_id, entry_c)
            .await
            .expect("merged ledger C"),
        Some(pack_d)
    );
    assert_eq!(
        store
            .count_installs_for_pack(pack_c)
            .await
            .expect("losing duplicate ledger"),
        0,
        "the losing duplicate no longer claims a repository install"
    );

    // Installed pack rows and paths from aliases survive untouched. The pack
    // that lost the ledger collision is still listed as a local install.
    let pack_b_row = db
        .voice_packs()
        .find_by_id(pack_b)
        .await
        .expect("pack B row")
        .expect("pack B still installed");
    assert_eq!(
        pack_b_row.file_path,
        format!("library/{upper_id}/voice-packs/{entry_b}/b.zip")
    );
    let pack_c_row = db
        .voice_packs()
        .find_by_id(pack_c)
        .await
        .expect("pack C row")
        .expect("pack C still installed");
    assert_eq!(
        pack_c_row.file_path,
        format!("library/{slashed_id}/voice-packs/{entry_a}/c.zip")
    );

    let items = library(&db).await;
    assert_eq!(items.len(), 4, "every installed pack row is preserved");
    let item = |pack_id| {
        items
            .iter()
            .find(|item| item.voice_pack_id == Some(pack_id))
            .expect("installed pack listed")
    };
    assert_eq!(item(pack_a).repository_id, Some(canonical_id));
    assert_eq!(item(pack_b).repository_id, Some(canonical_id));
    assert_eq!(item(pack_d).repository_id, Some(canonical_id));
    assert_eq!(item(pack_c).source, CatalogSource::Local);
    assert_eq!(item(pack_c).repository_id, None);
    db.close().await.expect("close");

    let db = Database::open(dir.path()).await.expect("reopen again");
    assert_eq!(only_official(&db).await.id, canonical_id);
    assert_eq!(
        db.repositories()
            .query_discover(&vp_query())
            .await
            .expect("discover after second reopen")
            .total,
        3
    );
    assert_eq!(
        db.repositories()
            .voice_pack_install(canonical_id, entry_c)
            .await
            .expect("ledger after second reopen"),
        Some(pack_d)
    );
    db.close().await.expect("close");
}

#[tokio::test]
async fn built_in_repository_rejects_disable_and_remove() {
    let db = fresh_db().await;
    let official = only_official(&db).await;
    let store = db.repositories();

    assert!(matches!(
        store.set_enabled(official.id, false).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    assert!(matches!(
        store.remove(official.id).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    assert!(
        store
            .set_enabled(official.id, true)
            .await
            .expect("enabling an already enabled built-in is a no-op"),
        "the row exists"
    );

    let after = store.get(official.id).await.expect("get").expect("present");
    assert!(after.enabled);
    assert!(after.built_in);
    assert_eq!(only_official(&db).await.id, official.id);
}

/// The guard reads only the stored `built_in` bit inside the mutation
/// transaction, so a sparse or partially corrupt legacy row is still protected
/// instead of failing open on a full domain decode.
#[tokio::test]
async fn sparse_built_in_row_is_protected_by_the_atomic_guard() {
    let db = fresh_db().await;
    let official = only_official(&db).await;
    db.fixture()
        .upsert_document(
            Collection::Repositories,
            &official.id.to_string(),
            serde_json::json!({
                "name": "Sparse official",
                "url": OFFICIAL_REPOSITORY_URL,
                "built_in": true,
            }),
        )
        .await
        .expect("replace with sparse built-in row");

    let store = db.repositories();
    assert!(matches!(
        store.set_enabled(official.id, false).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    assert!(matches!(
        store.remove(official.id).await,
        Err(RepositoryError::ProtectedBuiltIn)
    ));
    let row = db
        .fixture()
        .get_document(Collection::Repositories, &official.id.to_string())
        .await
        .expect("read sparse row")
        .expect("sparse row still present");
    assert_eq!(
        row.get("built_in"),
        Some(&serde_json::Value::Bool(true)),
        "rejected mutations must not alter or delete the row"
    );
}

#[tokio::test]
async fn user_repository_stays_mutable_beside_official_seed() {
    let db = fresh_db().await;
    let store = db.repositories();
    let user = repo("Mine", "https://example.com/mine");
    store.add(&user).await.expect("add user repository");

    assert!(store
        .set_enabled(user.id, false)
        .await
        .expect("disable user"));
    assert!(!store.get(user.id).await.unwrap().unwrap().enabled);
    assert!(store.set_enabled(user.id, true).await.expect("enable user"));
    assert!(store.remove(user.id).await.expect("remove user"));
    assert!(store.get(user.id).await.unwrap().is_none());
    assert!(only_official(&db).await.built_in);
}

#[tokio::test]
async fn count_installs_for_pack_with_no_installs_is_zero() {
    let db = fresh_db().await;
    let store = db.repositories();
    let count = store
        .count_installs_for_pack(VoicePackId::new())
        .await
        .expect("count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn voice_pack_entry_returns_entry_when_present_and_none_otherwise() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/entry-lookup");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let found = store
        .voice_pack_entry(r.id, entry_id)
        .await
        .expect("lookup")
        .expect("present");
    assert_eq!(found.meta.name.as_str(), "Pack");

    // Wrong entry id under the same repository.
    let missing = store
        .voice_pack_entry(r.id, Uuid::new_v4())
        .await
        .expect("lookup missing entry");
    assert!(missing.is_none());

    // Same entry id, but under a repository that never cached it.
    let other = repo("Other", "https://example.com/entry-lookup-other");
    store.add(&other).await.expect("add other");
    let wrong_repo = store
        .voice_pack_entry(other.id, entry_id)
        .await
        .expect("lookup wrong repo");
    assert!(wrong_repo.is_none());
}

/// "Nowość" flags the three newest valid, past publications across enabled
/// repositories, regardless of the active filters, in both feeds.
#[tokio::test]
async fn newest_flags_ignore_filters_future_and_invalid_dates() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/newest");
    store.add(&r).await.expect("add");
    let dated = [
        ("Future", Some("2999-01-01T00:00:00Z")),
        ("Invalid", Some("not-a-date")),
        ("Missing", None),
        ("A", Some("2026-05-01T00:00:00Z")),
        ("B", Some("2026-04-01T00:00:00Z")),
        ("C", Some("2026-03-01T00:00:00Z")),
        ("Oldest", Some("2026-02-01T00:00:00Z")),
    ];
    let entries: Vec<_> = dated
        .iter()
        .enumerate()
        .map(|(index, (name, date))| {
            let mut entry = voice_pack_entry(Uuid::from_u128(index as u128 + 1), name);
            entry.meta.published_at = date.map(str::to_owned);
            entry
        })
        .collect();
    store
        .replace_catalog(
            r.id,
            &RepositoryCatalog {
                voice_packs: entries,
            },
        )
        .await
        .expect("replace");

    let page = store.query_discover(&vp_query()).await.expect("discover");
    let mut new: Vec<_> = page
        .items
        .iter()
        .filter(|i| i.is_new)
        .map(|i| i.name.as_str())
        .collect();
    new.sort_unstable();
    assert_eq!(new, vec!["A", "B", "C"]);

    // A search that hides the newest entries does not promote older ones.
    let filtered = store
        .query_discover(&CatalogQuery {
            search: Some("Oldest".into()),
            ..vp_query()
        })
        .await
        .expect("filtered");
    assert_eq!(filtered.total, 1);
    assert!(!filtered.items[0].is_new);

    // The installed copy of a new pack carries the badge in the library too.
    install_pack_at(
        &db,
        r.id,
        Uuid::from_u128(4),
        VoicePackId::new(),
        "newestsum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;
    let mine = library(&db).await;
    assert_eq!(mine.len(), 1);
    assert!(mine[0].is_new);
}

#[tokio::test]
async fn repository_store_trait_methods_delegate_to_inherent_impls() {
    // Mirrors the equivalent settings/pack-overrides trait tests: drive every
    // `gr_core::RepositoryStore` method through a `dyn` reference so the
    // forwarding impl block itself is exercised, not just the inherent
    // methods `Database::repositories()` callers normally hit directly.
    let db = fresh_db().await;
    let inner = db.repositories();
    let store: &dyn RepositoryStoreTrait = &inner;

    let r = repo("Main", "https://example.com/trait-dispatch");
    store.add(&r).await.expect("trait add");

    let listed = store.list().await.expect("trait list");
    assert_eq!(listed.len(), 2, "official seed + added user repository");
    assert!(listed.iter().any(|repository| repository.id == r.id));

    let got = store.get(r.id).await.expect("trait get").expect("present");
    assert_eq!(got.id, r.id);

    store
        .set_last_refreshed(r.id, "2026-06-27T12:00:00Z")
        .await
        .expect("trait set_last_refreshed");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("trait replace_catalog");

    let page = store
        .query_discover(&vp_query())
        .await
        .expect("trait query_discover");
    assert_eq!(page.total, 1);
    assert!(store
        .list_library(&lib_query())
        .await
        .expect("trait list_library")
        .is_empty());

    let entry = store
        .voice_pack_entry(r.id, entry_id)
        .await
        .expect("trait voice_pack_entry")
        .expect("present");
    assert_eq!(entry.meta.name.as_str(), "Pack");

    let pack_id = VoicePackId::new();
    let pack = sample_pack(pack_id, "Pack", "traitdispatchsum");
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T12:00:00Z")
        .await
        .expect("trait record_voice_pack_install");

    assert_eq!(
        store
            .voice_pack_install(r.id, entry_id)
            .await
            .expect("trait voice_pack_install"),
        Some(pack_id)
    );
    assert_eq!(
        store
            .count_installs_for_pack(pack_id)
            .await
            .expect("trait count_installs_for_pack"),
        1
    );
    assert!(store
        .remove_voice_pack_install(r.id, entry_id)
        .await
        .expect("trait remove_voice_pack_install"));

    assert!(store.remove(r.id).await.expect("trait remove"));
}

#[tokio::test]
async fn voice_pack_repository_trait_methods_delegate_to_inherent_impls() {
    let db = fresh_db().await;
    let inner = db.voice_packs();
    let store: &dyn gr_core::VoicePackRepository = &inner;

    let pack = sample_pack(VoicePackId::new(), "Trait Pack", "vptraitsum");
    store.insert(&pack).await.expect("trait insert");

    let listed = store.list().await.expect("trait list");
    assert_eq!(listed, vec![pack.clone()]);

    let found = store
        .find_by_id(pack.id)
        .await
        .expect("trait find_by_id")
        .expect("present");
    assert_eq!(found, pack);

    let by_checksum = store
        .find_by_checksum(&pack.checksum)
        .await
        .expect("trait find_by_checksum")
        .expect("present");
    assert_eq!(by_checksum, pack);

    assert!(store.delete(pack.id).await.expect("trait delete"));
}

#[tokio::test]
async fn duplicate_url_is_rejected() {
    let db = fresh_db().await;
    let store = db.repositories();
    store
        .add(&repo("A", "https://example.com/repo"))
        .await
        .expect("add");
    let err = store
        .add(&repo("B", "https://example.com/repo"))
        .await
        .expect_err("duplicate");
    assert!(
        matches!(err, RepositoryError::DuplicateUrl(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn replace_catalog_is_queryable_and_replaces() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/repo");
    store.add(&r).await.expect("add");

    let id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(id, "Pack A")))
        .await
        .expect("replace");

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Pack A");
    assert!(!page.items[0].installed);
    assert_eq!(page.items[0].repository_name.as_deref(), Some("Main"));
    assert_eq!(page.items[0].locale.as_deref(), Some("pl-PL"));
    // Capability flags + cover ride the catalog body.
    assert!(page.items[0].has_preset);
    assert!(!page.items[0].has_plugin);
    assert_eq!(
        page.items[0].cover_url.as_deref(),
        Some("https://example.com/cover.jpg")
    );

    // Replacing wipes the previous catalog for that repo.
    store
        .replace_catalog(
            r.id,
            &catalog_with_vp(voice_pack_entry(Uuid::new_v4(), "Pack B")),
        )
        .await
        .expect("replace 2");
    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Pack B");
}

#[tokio::test]
async fn same_entry_uuid_isolated_per_repository() {
    let db = fresh_db().await;
    let store = db.repositories();
    let a = repo("A", "https://a.example.com");
    let b = repo("B", "https://b.example.com");
    store.add(&a).await.expect("add a");
    store.add(&b).await.expect("add b");

    let shared = Uuid::new_v4();
    store
        .replace_catalog(a.id, &catalog_with_vp(voice_pack_entry(shared, "Shared")))
        .await
        .expect("a");
    store
        .replace_catalog(b.id, &catalog_with_vp(voice_pack_entry(shared, "Shared")))
        .await
        .expect("b");

    // Install the shared entry under repo A only.
    let pack = sample_pack(VoicePackId::new(), "Shared", "packsum");
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(a.id, shared, pack.id, "2026-06-27T10:00:00Z")
        .await
        .expect("record");

    let mut q = vp_query();
    q.repository_ids = vec![a.id];
    let page_a = store.query_discover(&q).await.expect("a query");
    assert_eq!(page_a.total, 1);
    assert!(page_a.items[0].installed, "repo A should show installed");

    q.repository_ids = vec![b.id];
    let page_b = store.query_discover(&q).await.expect("b query");
    assert_eq!(page_b.total, 1);
    assert!(!page_b.items[0].installed, "repo B must be independent");

    // Shared pack referenced by exactly one ledger row.
    assert_eq!(store.count_installs_for_pack(pack.id).await.unwrap(), 1);
}

#[tokio::test]
async fn removing_repository_cascades_catalog_and_installs() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/repo");
    store.add(&r).await.expect("add");
    let id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(id, "Pack")))
        .await
        .expect("replace");

    store.remove(r.id).await.expect("remove");
    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 0);
}

#[tokio::test]
async fn local_pack_appears_in_the_library() {
    let db = fresh_db().await;
    let pack = sample_pack(VoicePackId::new(), "Local Pack", "localsum");
    db.voice_packs().insert(&pack).await.expect("insert");

    let items = library(&db).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name.as_str(), "Local Pack");
    assert_eq!(items[0].source, CatalogSource::Local);
    assert!(items[0].installed);
    assert_eq!(items[0].voice_pack_id, Some(pack.id));
}

#[tokio::test]
async fn discover_never_lists_local_packs() {
    let db = fresh_db().await;
    let store = db.repositories();

    let pack = sample_pack(VoicePackId::new(), "Local Pack", "excludelocalsum");
    db.voice_packs().insert(&pack).await.expect("insert local");

    let r = repo("Main", "https://example.com/exclude-local-repo");
    store.add(&r).await.expect("add");
    store
        .replace_catalog(
            r.id,
            &RepositoryCatalog {
                voice_packs: vec![voice_pack_entry(Uuid::new_v4(), "Repo Pack")],
            },
        )
        .await
        .expect("replace");

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Repo Pack");
}

#[tokio::test]
async fn embedded_preset_and_plugin_persist_on_pack_row() {
    let db = fresh_db().await;
    let preset = gr_core::Preset {
        rois: vec![gr_core::RoiPreset {
            name: "subtitle-bottom".to_owned(),
            rect: gr_core::RoiRect {
                x: 0.0,
                y: 0.7,
                width: 1.0,
                height: 0.3,
            },
            geometry: gr_core::RoiGeometry::default(),
            preprocessing: vec![],
            signal_detection: None,
            center_line_filter: None,
            line_appearance: None,
            strip_speaker_prefix: false,
            multi_line: None,
            speaker_label: None,
        }],
    };
    let mut pack = sample_pack(VoicePackId::new(), "Both", "bothsum");
    pack.preset = Some(preset.clone());
    pack.plugin = Some(EmbeddedPlugin {
        arch: PluginArch::X64,
        dll_path: format!("library/local/voice-packs/{}/plugin.dll", pack.id),
    });
    pack.cover_path = Some(format!(
        "library/local/voice-packs/{}/images/cover.jpg",
        pack.id
    ));

    db.voice_packs().insert(&pack).await.expect("insert");

    // find_by_id returns the full embedded bodies.
    let got = db
        .voice_packs()
        .find_by_id(pack.id)
        .await
        .expect("find")
        .expect("present");
    assert_eq!(got.preset, Some(preset));
    assert_eq!(got.plugin.as_ref().map(|p| p.arch), Some(PluginArch::X64));
    assert!(got
        .plugin
        .as_ref()
        .is_some_and(|p| p.dll_path.ends_with("plugin.dll")));
    assert!(got.cover_path.is_some());

    // The library advertises the capability flags + cover without reading
    // the embedded bodies.
    let items = library(&db).await;
    assert_eq!(items.len(), 1);
    assert!(items[0].has_preset);
    assert!(items[0].has_plugin);
    assert!(items[0].cover_url.is_some());

    let bare = sample_pack(VoicePackId::new(), "Bare", "baresum");
    db.voice_packs().insert(&bare).await.expect("insert bare");
    let items = library(&db).await;
    let bare = items.iter().find(|i| i.name.as_str() == "Bare").unwrap();
    assert!(!bare.has_preset);
    assert!(!bare.has_plugin);
}

#[tokio::test]
async fn query_filters_and_paginates() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/repo");
    store.add(&r).await.expect("add");

    let entries: Vec<VoicePackEntry> = (0..5)
        .map(|i| voice_pack_entry(Uuid::new_v4(), &format!("Pack {i}")))
        .collect();
    store
        .replace_catalog(
            r.id,
            &RepositoryCatalog {
                voice_packs: entries,
            },
        )
        .await
        .expect("replace");

    let mut q = vp_query();
    q.limit = 2;
    q.offset = 0;
    let page = store.query_discover(&q).await.expect("page 1");
    assert_eq!(page.total, 5);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].name.as_str(), "Pack 0");

    q.offset = 4;
    let page = store.query_discover(&q).await.expect("page 3");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].name.as_str(), "Pack 4");

    let mut q = vp_query();
    q.search = Some("Pack 3".to_owned());
    let page = store.query_discover(&q).await.expect("search");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Pack 3");
}

/// Reinstalling an already-ledgered entry (uninstall, then install again
/// with a new voice_pack_id) must overwrite the stale ledger row rather than
/// silently keeping the first install's id forever.
#[tokio::test]
async fn record_voice_pack_install_reinstall_updates_stale_pack_id() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/reinstall");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let first_pack = sample_pack(VoicePackId::new(), "Pack", "sum1");
    db.voice_packs()
        .insert(&first_pack)
        .await
        .expect("insert first");
    store
        .record_voice_pack_install(r.id, entry_id, first_pack.id, "2026-06-27T10:00:00Z")
        .await
        .expect("record first install");
    assert_eq!(
        store.voice_pack_install(r.id, entry_id).await.expect("get"),
        Some(first_pack.id)
    );

    let second_pack = sample_pack(VoicePackId::new(), "Pack", "sum2");
    db.voice_packs()
        .insert(&second_pack)
        .await
        .expect("insert second");
    store
        .record_voice_pack_install(r.id, entry_id, second_pack.id, "2026-06-27T11:00:00Z")
        .await
        .expect("record reinstall");

    assert_eq!(
        store.voice_pack_install(r.id, entry_id).await.expect("get"),
        Some(second_pack.id)
    );
}

/// A repository refresh commonly returns the same entries as before (only
/// metadata changes) — unlike `replace_catalog_is_queryable_and_replaces`,
/// which uses a fresh entry id on each call.
#[tokio::test]
async fn replace_catalog_reusing_same_entry_id_updates_in_place() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/repo-probe");
    store.add(&r).await.expect("add");

    let id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(id, "Pack A")))
        .await
        .expect("replace 1");

    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(id, "Pack A v2")))
        .await
        .expect("replace 2 with same entry id");

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Pack A v2");
}

/// A refresh rebuilds every `catalog` row for the repository from scratch
/// (delete + re-`CREATE`); install state is joined from the ledger at read
/// time, so the entry must still resolve to its on-disk pack afterwards.
#[tokio::test]
async fn refreshing_catalog_preserves_voice_pack_id_of_installed_entry() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/refresh-keeps-link");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace 1");

    let pack_id = VoicePackId::new();
    let pack = sample_pack_at(
        pack_id,
        "Pack",
        "refreshkeeps",
        format!("library/{}/voice-packs/{entry_id}/pack.zip", r.id),
    );
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    // A later refresh republishes the same entry (e.g. an unrelated
    // description edit) and must not clobber the install link.
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace 2 (refresh)");

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert!(page.items[0].installed);
    assert_eq!(page.items[0].voice_pack_id, Some(pack_id));
}

/// Regression test: "is this pack local?" is decided by the install ledger,
/// not by the file path. Local imports have no single layout — the legacy flat
/// `voice-packs/<id>.zip` predates the `library/local/...` one — so testing a
/// path prefix would hide older imports from the library entirely.
#[tokio::test]
async fn legacy_layout_local_pack_still_appears_in_the_feed() {
    let db = fresh_db().await;

    let id = VoicePackId::new();
    let pack = sample_pack_at(
        id,
        "Legacy Pack",
        "legacysum",
        "voice-packs/abc.zip".to_owned(),
    );
    db.voice_packs().insert(&pack).await.expect("insert");

    let items = library(&db).await;
    assert_eq!(
        items.len(),
        1,
        "a legacy-layout local pack must still be listed"
    );
    assert_eq!(items[0].name.as_str(), "Legacy Pack");
    assert_eq!(items[0].voice_pack_id, Some(id));
}

/// A repository install is listed once in the library, attributed to its
/// repository rather than as a local import.
#[tokio::test]
async fn repository_installed_pack_does_not_appear_twice() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/no-dup-repo");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let pack_id = VoicePackId::new();
    let pack = sample_pack_at(
        pack_id,
        "Pack",
        "nodupsum",
        format!("library/{}/voice-packs/{entry_id}/pack.zip", r.id),
    );
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    let items = library(&db).await;
    assert_eq!(items.len(), 1, "listed once: {items:?}");
    assert_eq!(items[0].source, CatalogSource::Repository);
    assert_eq!(items[0].repository_id, Some(r.id));
    assert_eq!(items[0].entry_id, Some(entry_id));
    assert_eq!(items[0].repository_name.as_deref(), Some("Main"));
    assert!(items[0].installed);
}

/// Uninstalling a repository pack leaves its entry browsable in Discover,
/// no longer installed.
#[tokio::test]
async fn uninstalled_repository_entry_is_not_installed_in_discover() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/uninstall-repo");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let pack_id = VoicePackId::new();
    let pack = sample_pack_at(
        pack_id,
        "Pack",
        "uninstallsum",
        format!("library/{}/voice-packs/{entry_id}/pack.zip", r.id),
    );
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    let page = store
        .query_discover(&vp_query())
        .await
        .expect("query before removal");
    assert!(
        page.items[0].installed,
        "sanity check: should start installed"
    );

    assert!(store
        .remove_voice_pack_install(r.id, entry_id)
        .await
        .expect("remove install"));
    // Mimic the rest of the uninstall command: the pack row itself is deleted too.
    db.voice_packs()
        .delete(pack_id)
        .await
        .expect("delete pack row");

    let page = store
        .query_discover(&vp_query())
        .await
        .expect("query after removal");
    assert_eq!(
        page.total, 1,
        "the catalog entry itself should remain (just no longer installed)"
    );
    assert!(
        !page.items[0].installed,
        "catalog row must be marked not-installed after uninstall"
    );
}

/// An uninstalled repository pack must drop out of the library entirely,
/// while staying browsable (and reinstallable) in Discover.
#[tokio::test]
async fn uninstalled_repository_pack_leaves_the_library() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/installed-feed");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let pack_id = VoicePackId::new();
    let pack = sample_pack_at(
        pack_id,
        "Pack",
        "installedfeedsum",
        format!("library/{}/voice-packs/{entry_id}/pack.zip", r.id),
    );
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    assert_eq!(library(&db).await.len(), 1, "sanity check: starts listed");

    // The uninstall command: drop the ledger row, then the pack row + files.
    store
        .remove_voice_pack_install(r.id, entry_id)
        .await
        .expect("remove install");
    db.voice_packs()
        .delete(pack_id)
        .await
        .expect("delete pack row");

    assert!(library(&db).await.is_empty());

    // It is still browsable (and reinstallable) on the available page.
    let page = store
        .query_discover(&vp_query())
        .await
        .expect("unfiltered feed");
    assert_eq!(page.total, 1);
    assert!(!page.items[0].installed);
}

/// A freshly installed repository pack whose version matches the catalog
/// entry it came from has nothing to update to.
#[tokio::test]
async fn installed_repository_pack_reports_no_update_when_versions_match() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/update-match");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "matchsum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert!(page.items[0].installed);
    assert_eq!(
        page.items[0].installed_version,
        Some(Version::parse("1.0.0").unwrap())
    );
    assert!(!page.items[0].update_available);
}

/// A repository refresh landing a newer catalog version than what's on disk
/// must surface `update_available` and keep reporting the installed pack's
/// own (older) version separately from the catalog's advertised one.
#[tokio::test]
async fn installed_repository_pack_reports_update_available_when_catalog_is_newer() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/update-newer");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    let pack_id = VoicePackId::new();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace v1");
    // Install at 1.0.0 (before any refresh landed a newer catalog entry).
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "oldsum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    // A later refresh republishes the same entry id at 1.1.0.
    let mut newer = voice_pack_entry(entry_id, "Pack");
    newer.meta.version = Version::parse("1.1.0").unwrap();
    store
        .replace_catalog(r.id, &catalog_with_vp(newer))
        .await
        .expect("replace v2");

    let mine = library(&db).await;
    assert_eq!(mine.len(), 1);
    assert!(
        mine[0].update_available,
        "the library offers the update too"
    );
    assert_eq!(mine[0].version, Version::parse("1.1.0").unwrap());
    assert_eq!(
        mine[0].installed_version,
        Some(Version::parse("1.0.0").unwrap())
    );

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert!(page.items[0].installed);
    assert_eq!(page.items[0].version, Version::parse("1.1.0").unwrap());
    assert_eq!(
        page.items[0].installed_version,
        Some(Version::parse("1.0.0").unwrap())
    );
    assert!(
        page.items[0].update_available,
        "installed 1.0.0 must report an update to catalog's 1.1.0"
    );
}

/// A not-yet-installed repository entry has no installed version to compare
/// and must never claim an update is available.
#[tokio::test]
async fn uninstalled_repository_item_has_no_installed_version() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/update-uninstalled");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert!(!page.items[0].installed);
    assert_eq!(page.items[0].installed_version, None);
    assert!(!page.items[0].update_available);
}

/// Local imports have no upstream feed to lag behind: `installed_version`
/// mirrors `version` and `update_available` is always false.
#[tokio::test]
async fn local_pack_never_reports_update_available() {
    let db = fresh_db().await;
    let pack = sample_pack(VoicePackId::new(), "Local Pack", "localupdatesum");
    db.voice_packs().insert(&pack).await.expect("insert");

    let items = library(&db).await;
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].installed_version,
        Some(Version::parse("1.0.0").unwrap())
    );
    assert!(!items[0].update_available);
}

/// After an update replaces the installed pack (new `voice_pack_id` recorded
/// against the same ledger entry, at the catalog's newer version),
/// `update_available` must flip back to false and `installed_version` must
/// track the new pack's version — this is the exact ledger write the
/// `update_voice_pack_entry` command performs.
#[tokio::test]
async fn updating_installed_pack_clears_update_available() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/update-applied");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    let old_pack_id = VoicePackId::new();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace v1");
    install_pack_at(
        &db,
        r.id,
        entry_id,
        old_pack_id,
        "appliedold",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    let mut newer = voice_pack_entry(entry_id, "Pack");
    newer.meta.version = Version::parse("1.1.0").unwrap();
    store
        .replace_catalog(r.id, &catalog_with_vp(newer))
        .await
        .expect("replace v2");

    // Sanity check: update is flagged available before it's applied.
    let page = store.query_discover(&vp_query()).await.expect("before");
    assert!(page.items[0].update_available);

    // Apply the update: a new pack row at the newer version, ledger repointed.
    let new_pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        new_pack_id,
        "appliednew",
        "1.1.0",
        "2026-06-27T11:00:00Z",
    )
    .await;
    db.voice_packs()
        .delete(old_pack_id)
        .await
        .expect("delete old pack");

    let page = store.query_discover(&vp_query()).await.expect("after");
    assert_eq!(page.total, 1);
    assert_eq!(
        page.items[0].voice_pack_id,
        Some(new_pack_id),
        "the entry must resolve to the new pack, not the removed one"
    );
    assert_eq!(
        page.items[0].installed_version,
        Some(Version::parse("1.1.0").unwrap())
    );
    assert!(
        !page.items[0].update_available,
        "installed pack now matches the catalog's latest version"
    );
    assert_eq!(
        store.voice_pack_install(r.id, entry_id).await.expect("get"),
        Some(new_pack_id)
    );
}

/// Uninstalling is idempotent: clicking it again (or retrying after a partial
/// failure) must not error, and must leave the entry not-installed rather than
/// resurrecting the flag.
#[tokio::test]
async fn remove_voice_pack_install_is_idempotent() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/idempotent-uninstall");
    store.add(&r).await.expect("add");

    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");

    let pack_id = VoicePackId::new();
    let pack = sample_pack_at(
        pack_id,
        "Pack",
        "idempotentsum",
        format!("library/{}/voice-packs/{entry_id}/pack.zip", r.id),
    );
    db.voice_packs().insert(&pack).await.expect("insert pack");
    store
        .record_voice_pack_install(r.id, entry_id, pack_id, "2026-06-27T10:00:00Z")
        .await
        .expect("record install");

    assert!(
        store
            .remove_voice_pack_install(r.id, entry_id)
            .await
            .expect("first removal"),
        "first removal reports the ledger row existed"
    );
    // The real uninstall drops the pack row alongside the ledger row.
    db.voice_packs()
        .delete(pack_id)
        .await
        .expect("delete pack row");
    assert!(
        !store
            .remove_voice_pack_install(r.id, entry_id)
            .await
            .expect("second removal must not error"),
        "second removal reports nothing was there"
    );

    let page = store.query_discover(&vp_query()).await.expect("query");
    assert_eq!(page.total, 1);
    assert!(!page.items[0].installed);
    assert_eq!(
        store.voice_pack_install(r.id, entry_id).await.expect("get"),
        None
    );
}

#[tokio::test]
async fn disabled_repository_leaves_discovery_but_installed_packs_stay_in_my_library() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/disable");
    store.add(&r).await.expect("add");
    assert!(store.get(r.id).await.unwrap().unwrap().enabled);

    let installed_entry = Uuid::new_v4();
    let mut cached = voice_pack_entry(installed_entry, "Installed");
    cached.meta.version = Version::parse("1.1.0").unwrap();
    let catalog = RepositoryCatalog {
        voice_packs: vec![cached, voice_pack_entry(Uuid::new_v4(), "Available")],
    };
    store
        .replace_catalog(r.id, &catalog)
        .await
        .expect("replace");
    install_pack_at(
        &db,
        r.id,
        installed_entry,
        VoicePackId::new(),
        "disabledrepo",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;
    assert_eq!(store.query_discover(&vp_query()).await.unwrap().total, 2);

    assert!(store.set_enabled(r.id, false).await.expect("disable"));
    assert!(!store.get(r.id).await.unwrap().unwrap().enabled);

    // Discovery lists nothing from a disabled repository, installed packs included.
    assert_eq!(store.query_discover(&vp_query()).await.unwrap().total, 0);

    // The user's own library still lists the installed pack, and the cached
    // entry still offers its update.
    let mine = library(&db).await;
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].repository_id, Some(r.id));
    assert!(mine[0].update_available);
    let filtered = store
        .list_library(&LibraryQuery {
            repository_ids: vec![r.id],
            ..lib_query()
        })
        .await
        .expect("filtered library");
    assert_eq!(filtered.len(), 1);

    assert!(store.set_enabled(r.id, true).await.expect("enable"));
    assert_eq!(store.query_discover(&vp_query()).await.unwrap().total, 2);
}

/// Confirmed bug: an installed pack whose entry the repository's index stops
/// listing used to vanish from "Moja Biblioteka" (which was built from the
/// catalog cache) and could not be uninstalled from the UI.
#[tokio::test]
async fn pack_dropped_upstream_stays_in_the_library_and_uninstalls() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/dropped");
    store.add(&r).await.expect("add");
    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");
    let pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "droppedsum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    // The author drops the pack from the index.
    store
        .replace_catalog(
            r.id,
            &RepositoryCatalog {
                voice_packs: vec![],
            },
        )
        .await
        .expect("refresh without the entry");
    assert_eq!(store.query_discover(&vp_query()).await.unwrap().total, 0);

    let mine = library(&db).await;
    assert_eq!(mine.len(), 1, "the installed pack must stay listed");
    assert_eq!(mine[0].source, CatalogSource::Repository);
    assert_eq!(mine[0].repository_name.as_deref(), Some("Main"));
    assert_eq!(mine[0].entry_id, Some(entry_id));
    assert_eq!(mine[0].voice_pack_id, Some(pack_id));
    assert!(!mine[0].update_available);

    // What `uninstall_voice_pack_entry` does: ledger row, then the pack.
    assert!(store
        .remove_voice_pack_install(r.id, entry_id)
        .await
        .expect("remove install"));
    db.voice_packs().delete(pack_id).await.expect("delete pack");
    assert!(library(&db).await.is_empty());
}

/// Removing a repository drops its install ledger, so its packs stay in the
/// library as local imports (their files are untouched).
#[tokio::test]
async fn removed_repository_installs_stay_in_the_library_as_local() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/removed");
    store.add(&r).await.expect("add");
    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");
    let pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "removedsum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    store.remove(r.id).await.expect("remove repository");

    let mine = library(&db).await;
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].source, CatalogSource::Local);
    assert_eq!(mine[0].voice_pack_id, Some(pack_id));
    assert_eq!(mine[0].entry_id, None);
}

/// A ledger row whose pack row is gone (an update that failed after removing
/// the old version) must not report the entry as installed.
#[tokio::test]
async fn orphan_ledger_row_is_not_installed() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/orphan");
    store.add(&r).await.expect("add");
    let entry_id = Uuid::new_v4();
    store
        .replace_catalog(r.id, &catalog_with_vp(voice_pack_entry(entry_id, "Pack")))
        .await
        .expect("replace");
    let pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "orphansum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;
    // Bypass the delete cascade, as data written by older builds can.
    db.fixture()
        .delete_document(Collection::VoicePacks, &pack_id.to_string())
        .await
        .expect("raw delete");

    let page = store.query_discover(&vp_query()).await.expect("discover");
    assert_eq!(page.total, 1);
    assert!(!page.items[0].installed);
    assert_eq!(page.items[0].voice_pack_id, None);
    assert!(library(&db).await.is_empty());
}

/// Deleting a pack (the local "remove" path) also drops its ledger rows.
#[tokio::test]
async fn deleting_a_pack_removes_its_ledger_rows() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/delete-cascade");
    store.add(&r).await.expect("add");
    let entry_id = Uuid::new_v4();
    let pack_id = VoicePackId::new();
    install_pack_at(
        &db,
        r.id,
        entry_id,
        pack_id,
        "cascadesum",
        "1.0.0",
        "2026-06-27T10:00:00Z",
    )
    .await;

    assert!(db.voice_packs().delete(pack_id).await.expect("delete"));
    assert_eq!(store.count_installs_for_pack(pack_id).await.unwrap(), 0);
    assert_eq!(
        store.voice_pack_install(r.id, entry_id).await.unwrap(),
        None
    );
}

/// Catalog rows written by older builds still carry the install mirror
/// (`body.installed`, `voice_pack_id`). It must be ignored: install state
/// comes from the ledger only.
#[tokio::test]
async fn legacy_catalog_install_mirror_is_ignored() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/legacy-mirror");
    store.add(&r).await.expect("add");
    let entry_id = Uuid::new_v4();
    let mut body = serde_json::to_value(voice_pack_entry(entry_id, "Legacy")).unwrap();
    body["installed"] = serde_json::Value::Bool(true);
    db.fixture()
        .upsert_document(
            Collection::Catalog,
            &format!("{}:{entry_id}", r.id),
            serde_json::json!({
                "repository_id": r.id.to_string(),
                "content_type": "voice_pack",
                "entry_id": entry_id.to_string(),
                "voice_pack_id": VoicePackId::new().to_string(),
                "source": "repository",
                "repository_name": "Main",
                "body": body,
            }),
        )
        .await
        .expect("legacy row");

    let page = store.query_discover(&vp_query()).await.expect("discover");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Legacy");
    assert!(!page.items[0].installed);
    assert_eq!(page.items[0].voice_pack_id, None);
    assert!(library(&db).await.is_empty());
}

#[tokio::test]
async fn set_enabled_on_missing_repository_reports_absent() {
    let db = fresh_db().await;
    assert!(!db
        .repositories()
        .set_enabled(RepositoryId::new(), false)
        .await
        .expect("set_enabled"));
}

/// Rows persisted before `enabled` existed have no such column; they must load
/// as enabled instead of failing the whole list on a `null` boolean.
#[tokio::test]
async fn legacy_repository_row_without_enabled_loads_as_enabled() {
    let db = fresh_db().await;
    let store = db.repositories();
    let id = RepositoryId::new();
    db.fixture()
        .upsert_document(
            Collection::Repositories,
            &id.to_string(),
            serde_json::json!({
                "name": "Legacy",
                "url": "https://example.com/legacy",
                "added_at": "2026-01-01T00:00:00Z",
                "last_refreshed_at": serde_json::Value::Null,
            }),
        )
        .await
        .expect("create legacy repository");

    let listed = store.list().await.expect("list");
    assert_eq!(listed.len(), 2, "official seed + legacy user repository");
    let legacy = listed
        .iter()
        .find(|repository| repository.id == id)
        .expect("legacy repository listed");
    assert!(legacy.enabled);
    assert!(!legacy.built_in);
    let stored = store.get(id).await.expect("get").expect("present");
    assert!(stored.enabled);
    assert!(!stored.built_in);
}

/// A catalog refresh that fails part-way must leave the previous cache
/// intact instead of exposing a half-written generation.
#[tokio::test]
async fn catalog_refresh_rolls_back_on_duplicate_entry() {
    let db = fresh_db().await;
    let store = db.repositories();
    let r = repo("Main", "https://example.com/rollback");
    store.add(&r).await.expect("add");

    let old_entry = voice_pack_entry(Uuid::new_v4(), "Old cache");
    store
        .replace_catalog(r.id, &catalog_with_vp(old_entry))
        .await
        .expect("seed old catalog");

    let duplicated = Uuid::new_v4();
    let failed = RepositoryCatalog {
        voice_packs: vec![
            voice_pack_entry(duplicated, "First duplicate"),
            voice_pack_entry(duplicated, "Second duplicate"),
        ],
    };
    store
        .replace_catalog(r.id, &failed)
        .await
        .expect_err("duplicate catalog entry must fail");

    let page = store.query_discover(&vp_query()).await.expect("discover");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].name.as_str(), "Old cache");
}

/// `set_enabled` and `set_last_refreshed` are narrow document updates: fields
/// this adapter does not know must survive, and booleans/nulls must keep their
/// JSON types rather than becoming integers or strings.
#[tokio::test]
async fn narrow_repository_updates_preserve_unknown_fields_and_json_types() {
    let db = fresh_db().await;
    let id = RepositoryId::new();
    db.fixture()
        .upsert_document(
            Collection::Repositories,
            &id.to_string(),
            serde_json::json!({
                "name": "Narrow",
                "url": "https://example.com/narrow",
                "added_at": "2026-01-01T00:00:00Z",
                "last_refreshed_at": serde_json::Value::Null,
                "enabled": true,
                "future_field": { "keep": [1, 2, 3] },
            }),
        )
        .await
        .expect("seed repository");

    assert!(db
        .repositories()
        .set_enabled(id, false)
        .await
        .expect("set_enabled"));

    let doc = db
        .fixture()
        .get_document(Collection::Repositories, &id.to_string())
        .await
        .expect("read repository")
        .expect("repository row");
    assert_eq!(doc.get("enabled"), Some(&serde_json::Value::Bool(false)));
    assert!(doc.get("last_refreshed_at").is_some_and(|v| v.is_null()));
    assert_eq!(
        doc.get("future_field"),
        Some(&serde_json::json!({ "keep": [1, 2, 3] }))
    );

    db.repositories()
        .set_last_refreshed(id, "2026-06-27T12:00:00Z")
        .await
        .expect("set_last_refreshed");

    let doc = db
        .fixture()
        .get_document(Collection::Repositories, &id.to_string())
        .await
        .expect("read repository")
        .expect("repository row");
    assert_eq!(
        doc.get("last_refreshed_at"),
        Some(&serde_json::Value::String(
            "2026-06-27T12:00:00Z".to_owned()
        ))
    );
    assert_eq!(doc.get("enabled"), Some(&serde_json::Value::Bool(false)));
    assert_eq!(
        doc.get("future_field"),
        Some(&serde_json::json!({ "keep": [1, 2, 3] }))
    );
}

/// The frontend serializer clamps `zip_size_bytes` to `u32`, but the storage
/// document must keep the original `u64`. A 10 GiB pack must survive the raw
/// row, the Library projection and a file-backed close/reopen unchanged.
#[tokio::test]
async fn voice_pack_size_above_u32_max_is_preserved_in_storage_and_library() {
    const TEN_GIB: u64 = 10 * 1024 * 1024 * 1024;
    assert!(TEN_GIB > u64::from(u32::MAX));

    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::open(dir.path()).await.expect("open disk db");
    let mut pack = sample_pack(VoicePackId::new(), "Ten GiB pack", "ten-gib-sum");
    pack.zip_size_bytes = TEN_GIB;
    db.voice_packs().insert(&pack).await.expect("insert pack");

    let doc = db
        .fixture()
        .get_document(Collection::VoicePacks, &pack.id.to_string())
        .await
        .expect("read pack")
        .expect("pack row");
    assert_eq!(
        doc.get("zip_size_bytes")
            .and_then(serde_json::Value::as_u64),
        Some(TEN_GIB)
    );
    assert_eq!(
        db.voice_packs()
            .find_by_id(pack.id)
            .await
            .expect("find pack")
            .expect("pack row")
            .zip_size_bytes,
        TEN_GIB
    );
    let items = library(&db).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].file_size_bytes, TEN_GIB);

    db.close().await.expect("close");
    let reopened = Database::open(dir.path()).await.expect("reopen disk db");
    let doc = reopened
        .fixture()
        .get_document(Collection::VoicePacks, &pack.id.to_string())
        .await
        .expect("read pack after reopen")
        .expect("pack row");
    assert_eq!(
        doc.get("zip_size_bytes")
            .and_then(serde_json::Value::as_u64),
        Some(TEN_GIB)
    );
    assert_eq!(
        reopened
            .voice_packs()
            .find_by_id(pack.id)
            .await
            .expect("find pack after reopen")
            .expect("pack row")
            .zip_size_bytes,
        TEN_GIB
    );
    let items = library(&reopened).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].file_size_bytes, TEN_GIB);
}
