//! Production-path evidence for the VUX-37 SQLite substrate and resumable
//! legacy-store reset. Every fixture is a disposable temp directory; no real
//! user data is touched.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use gr_core::{
    DeveloperSettings, OverlaySettings, SoundSettings, SystemSettings, OFFICIAL_REPOSITORY_URL,
};
use gr_db::{
    database_path, Collection, DbError, ResetFaultPlan, SqlDatabase, SqliteDiagnostics,
    StartupPause,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use tempfile::TempDir;

const LEGACY_DIRS: [&str; 4] = ["manifest", "sstables", "wal", "vlog"];

#[test]
fn sql_database_is_send_sync_and_clone() {
    fn assert_traits<T: Send + Sync + Clone>() {}
    assert_traits::<SqlDatabase>();
}

fn tempdir() -> TempDir {
    tempfile::tempdir().expect("temp dir")
}

async fn open(directory: &Path) -> SqlDatabase {
    SqlDatabase::open(directory)
        .await
        .unwrap_or_else(|error| panic!("open {}: {error}", directory.display()))
}

async fn close(db: SqlDatabase) {
    db.close().await.expect("close");
    drop(db);
}

async fn doc(db: &SqlDatabase, collection: Collection, id: &str) -> Value {
    db.get_document(collection, id)
        .await
        .expect("get document")
        .unwrap_or_else(|| panic!("missing {} {id}", collection.name()))
}

async fn upsert(db: &SqlDatabase, collection: Collection, id: &str, doc: &Value) {
    db.upsert_document(collection, id, doc)
        .await
        .expect("upsert");
}

fn write_store(directory: &Path) {
    for entry in LEGACY_DIRS {
        let path = directory.join(entry);
        fs::create_dir_all(&path).expect("legacy dir");
        fs::write(path.join("0001.data"), b"legacy store data").expect("legacy file");
    }
    fs::write(directory.join("MIGRATING"), b"interrupted conversion").expect("marker");
}

fn write_sentinels(directory: &Path) {
    let files = [
        ("sessions/session-1.log.jsonl", b"session log".as_slice()),
        ("duck-journal.json", b"{\"ducked\":[42]}".as_slice()),
        ("hook-runtime/gr_hook_runtime_x64.dll", b"dll".as_slice()),
        ("library/voice-packs/pack.zip", b"pack archive".as_slice()),
        (
            "_surrealkv_v0_backup/manifest/0001",
            b"old backup".as_slice(),
        ),
        ("surrealdb3-backup/manifest/0001", b"v3 backup".as_slice()),
        ("notes.txt", b"unrelated".as_slice()),
        ("MIGRATING_ROCKSDB", b"rocks marker".as_slice()),
        ("CURRENT", b"rocks current".as_slice()),
        ("MANIFEST-000001", b"rocks manifest".as_slice()),
    ];
    for (name, contents) in files {
        let path = directory.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("sentinel parent");
        }
        fs::write(path, contents).expect("sentinel");
    }
    fs::write(directory.join("LOCK"), b"existing lock bytes").expect("lock sentinel");
}

fn assert_sentinels(directory: &Path) {
    let files = [
        ("sessions/session-1.log.jsonl", b"session log".as_slice()),
        ("duck-journal.json", b"{\"ducked\":[42]}".as_slice()),
        ("hook-runtime/gr_hook_runtime_x64.dll", b"dll".as_slice()),
        ("library/voice-packs/pack.zip", b"pack archive".as_slice()),
        (
            "_surrealkv_v0_backup/manifest/0001",
            b"old backup".as_slice(),
        ),
        ("surrealdb3-backup/manifest/0001", b"v3 backup".as_slice()),
        ("notes.txt", b"unrelated".as_slice()),
        ("MIGRATING_ROCKSDB", b"rocks marker".as_slice()),
        ("CURRENT", b"rocks current".as_slice()),
        ("MANIFEST-000001", b"rocks manifest".as_slice()),
        ("LOCK", b"existing lock bytes".as_slice()),
    ];
    for (name, contents) in files {
        assert_eq!(
            fs::read(directory.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")),
            contents,
            "{name} must survive the reset"
        );
    }
}

fn assert_store_absent(directory: &Path) {
    for entry in LEGACY_DIRS {
        assert!(!directory.join(entry).exists(), "{entry} must be removed");
    }
    assert!(
        !directory.join("MIGRATING").exists(),
        "MIGRATING must be removed"
    );
}

fn assert_store_present(directory: &Path) {
    for entry in LEGACY_DIRS {
        assert!(directory.join(entry).exists(), "{entry} must still exist");
    }
    assert!(
        directory.join("MIGRATING").exists(),
        "MIGRATING must still exist"
    );
}

fn db_state(path: &Path) -> Option<String> {
    Connection::open(path)
        .ok()?
        .query_row("SELECT state FROM db_state WHERE id = 1", [], |row| {
            row.get(0)
        })
        .ok()
}

fn direct(path: &Path) -> Connection {
    Connection::open(path).expect("open sqlite directly")
}

#[tokio::test]
async fn open_creates_documented_schema_indexes_and_pragmas() {
    let root = tempdir();
    let db = open(root.path()).await;
    let diagnostics = db.diagnostics().await.expect("diagnostics");

    eprintln!("bundled SQLite version: {}", diagnostics.sqlite_version);
    assert!(
        diagnostics.sqlite_version.starts_with("3."),
        "bundled SQLite version: {}",
        diagnostics.sqlite_version
    );
    assert_eq!(diagnostics.journal_mode, "wal");
    assert_eq!(diagnostics.synchronous, 2, "synchronous must be FULL");
    assert_eq!(diagnostics.busy_timeout_ms, 5_000);
    assert!(diagnostics.foreign_keys);
    assert_eq!(diagnostics.user_version, 1);
    assert_eq!(diagnostics.state.as_deref(), Some("initialized"));
    for table in [
        "meta",
        "settings",
        "shortcuts",
        "repositories",
        "voice_packs",
        "catalog",
        "installed_voice_packs",
        "pack_overrides",
        "db_state",
    ] {
        assert!(
            diagnostics.tables.iter().any(|name| name == table),
            "missing table {table}: {:?}",
            diagnostics.tables
        );
    }
    for index in [
        "idx_meta_version",
        "idx_settings_category",
        "idx_shortcuts_accelerator",
        "idx_repositories_url",
        "idx_voice_packs_checksum",
        "idx_catalog_lookup",
        "idx_ivp_pk",
        "idx_ivp_pack",
        "idx_pack_overrides_pack",
    ] {
        assert!(
            diagnostics.indexes.iter().any(|name| name == index),
            "missing index {index}: {:?}",
            diagnostics.indexes
        );
    }
    assert_eq!(
        db.file_path(),
        Some(database_path(root.path()).as_path()),
        "database must live inside the caller's data directory"
    );
    assert!(database_path(root.path()).is_file());
    close(db).await;
}

/// The official repository seed is part of the same startup transaction that
/// runs after the legacy SurrealKV store has been removed. A pre-seed write
/// would be discarded by that reset, so this asserts the ordering on the
/// production disk path rather than only the in-memory test helper.
#[tokio::test]
async fn legacy_reset_seeds_exactly_one_enabled_official_repository() {
    let root = tempdir();
    write_store(root.path());
    let db = open(root.path()).await;
    assert_store_absent(root.path());

    let repositories = db
        .list_documents(Collection::Repositories)
        .await
        .expect("list repositories");
    let official = repositories
        .iter()
        .filter(|row| row.doc.get("url").and_then(Value::as_str) == Some(OFFICIAL_REPOSITORY_URL))
        .collect::<Vec<_>>();
    assert_eq!(
        official.len(),
        1,
        "exactly one official repository after the legacy reset"
    );
    assert_eq!(official[0].doc.get("built_in"), Some(&Value::Bool(true)));
    assert_eq!(official[0].doc.get("enabled"), Some(&Value::Bool(true)));
    assert_eq!(
        official[0].doc.get("name").and_then(Value::as_str),
        Some("GameReader Official")
    );

    close(db).await;
}

#[tokio::test]
async fn memory_worker_has_equivalent_seeds_and_private_connection() {
    let db = SqlDatabase::open_memory().await.expect("memory open");
    let diagnostics: SqliteDiagnostics = db.diagnostics().await.expect("diagnostics");
    assert_eq!(diagnostics.user_version, 1);
    assert_eq!(diagnostics.state.as_deref(), Some("initialized"));
    assert!(db.file_path().is_none());
    assert_eq!(
        db.count_documents(Collection::Settings).await.unwrap(),
        4,
        "four eager settings categories: the OCR baseline is code, and library is lazy"
    );
    assert_eq!(
        db.count_documents(Collection::Shortcuts).await.unwrap(),
        8,
        "one row per ShortcutAction"
    );
    let meta = doc(&db, Collection::Meta, "schema_version").await;
    assert_eq!(meta["version"], 1);
    db.close().await.expect("memory close");
}

#[tokio::test]
async fn seeded_settings_deserialize_to_the_domain_defaults() {
    let db = SqlDatabase::open_memory().await.expect("memory open");
    let cases = [
        (
            "system",
            serde_json::to_string(&SystemSettings::default()).unwrap(),
        ),
        (
            "sound",
            serde_json::to_string(&SoundSettings::default()).unwrap(),
        ),
        (
            "overlay",
            serde_json::to_string(&OverlaySettings::default()).unwrap(),
        ),
        (
            "developer",
            serde_json::to_string(&DeveloperSettings::default()).unwrap(),
        ),
    ];
    for (category, expected) in cases {
        let row = doc(&db, Collection::Settings, category).await;
        assert_eq!(row["category"], category);
        let value_json = row["value_json"].as_str().expect("value_json string");
        assert_eq!(value_json, expected, "seeded {category} value");
        // The seeded blob must stay a string that the domain can decode.
        let _: Value = serde_json::from_str(value_json).expect("inner JSON");
        assert!(row["updated_at"].is_string());
    }
    assert!(
        db.get_document(Collection::Settings, "library")
            .await
            .unwrap()
            .is_none(),
        "library settings stay lazy"
    );
    db.close().await.expect("memory close");
}

#[tokio::test]
async fn bootstrap_never_overwrites_existing_settings_or_shortcuts() {
    let root = tempdir();
    let db = open(root.path()).await;
    let modified_settings = json!({
        "category": "sound",
        "value_json": "{\"master_volume\":7}",
        "updated_at": "manual",
        "unknown_field": {"kept": true}
    });
    upsert(&db, Collection::Settings, "sound", &modified_settings).await;
    let modified_shortcut = json!({
        "action": "volume_up",
        "accelerator": "F1",
        "updated_at": "manual"
    });
    upsert(&db, Collection::Shortcuts, "volume_up", &modified_shortcut).await;
    close(db).await;

    let db = open(root.path()).await;
    assert_eq!(
        doc(&db, Collection::Settings, "sound").await,
        modified_settings
    );
    assert_eq!(
        doc(&db, Collection::Shortcuts, "volume_up").await,
        modified_shortcut
    );
    close(db).await;
}

#[tokio::test]
async fn stored_ocr_baseline_from_older_releases_is_removed_on_open() {
    let root = tempdir();
    let db = open(root.path()).await;
    let stale = json!({
        "category": "ocr",
        "value_json": "{\"confidence_threshold\":0.6}",
        "updated_at": "manual"
    });
    upsert(&db, Collection::Settings, "ocr", &stale).await;
    close(db).await;

    let db = open(root.path()).await;
    assert!(
        db.get_document(Collection::Settings, "ocr")
            .await
            .unwrap()
            .is_none(),
        "the OCR baseline lives in code; a stored copy would only drift"
    );
    close(db).await;
}

#[tokio::test]
async fn missing_shortcut_action_is_backfilled_without_stealing_a_conflict() {
    let root = tempdir();
    let db = open(root.path()).await;
    assert!(db
        .delete_document(Collection::Shortcuts, "show_session")
        .await
        .unwrap());
    upsert(
        &db,
        Collection::Shortcuts,
        "volume_up",
        &json!({
            "action": "volume_up",
            "accelerator": "Home",
            "updated_at": "manual"
        }),
    )
    .await;
    close(db).await;

    let db = open(root.path()).await;
    assert_eq!(
        doc(&db, Collection::Shortcuts, "volume_up").await["accelerator"],
        "Home",
        "user remap is preserved"
    );
    assert!(
        db.get_document(Collection::Shortcuts, "show_session")
            .await
            .unwrap()
            .is_none(),
        "a default whose accelerator is claimed must be skipped, not steal Home"
    );
    // A missing action whose default key is free is backfilled.
    assert!(db
        .delete_document(Collection::Shortcuts, "skip")
        .await
        .unwrap());
    close(db).await;
    let db = open(root.path()).await;
    assert_eq!(
        doc(&db, Collection::Shortcuts, "skip").await["accelerator"],
        "End"
    );
    close(db).await;
}

#[tokio::test]
async fn required_identity_fields_and_null_handling_are_typed() {
    let db = SqlDatabase::open_memory().await.expect("memory open");
    let invalid = [
        (
            Collection::Settings,
            "sound",
            json!({"category": "other", "value_json": "{}"}),
        ),
        (
            Collection::Settings,
            "sound",
            json!({"category": "sound", "value_json": 3}),
        ),
        (
            Collection::Shortcuts,
            "skip",
            json!({"action": "skip", "accelerator": ""}),
        ),
        (
            Collection::Repositories,
            "r1",
            json!({"name": "Repo", "url": null}),
        ),
        (
            Collection::VoicePacks,
            "p1",
            json!({
                "name": "Pack", "version": "1.0.0", "checksum": null,
                "file_path": "pack.zip"
            }),
        ),
        (
            Collection::Catalog,
            "wrong:id",
            json!({
                "repository_id": "r1", "content_type": "voice_pack",
                "entry_id": "e1", "body": {}
            }),
        ),
        (
            Collection::InstalledVoicePacks,
            "r1:wrong",
            json!({
                "repository_id": "r1", "entry_id": "e1",
                "voice_pack_id": "p1"
            }),
        ),
        (
            Collection::PackOverrides,
            "p1",
            json!({"pack_identity": "p2", "value_json": "{}"}),
        ),
        (Collection::Meta, "schema_version", json!({"version": "1"})),
        (
            Collection::Catalog,
            "r1:e1",
            json!({
                "repository_id": "r1", "content_type": "voice_pack",
                "entry_id": "e1", "body": []
            }),
        ),
    ];
    for (collection, id, document) in invalid {
        let error = db
            .insert_document(collection, id, &document)
            .await
            .expect_err("invalid document");
        assert!(
            matches!(error, DbError::InvalidDocument { .. }),
            "{collection:?} {id}: {error}"
        );
    }

    // Optional fields may be null, unknown fields survive, and intentionally
    // malformed inner value_json remains an opaque string.
    let pack = json!({
        "name": "Pack",
        "version": "1.0.0",
        "checksum": "sum",
        "file_path": "pack.zip",
        "manifest_id": null,
        "zip_size_bytes": 4_294_967_296_u64,
        "unknown": {"nested": [1, true, null], "large": 9_007_199_254_740_993_u64}
    });
    db.insert_document(Collection::VoicePacks, "p1", &pack)
        .await
        .expect("nullable optional fields");
    assert_eq!(doc(&db, Collection::VoicePacks, "p1").await, pack);
    let overrides = json!({"value_json": "{not valid json", "updated_at": "x"});
    db.insert_document(Collection::PackOverrides, "p1", &overrides)
        .await
        .expect("opaque value_json");
    assert_eq!(
        doc(&db, Collection::PackOverrides, "p1").await["value_json"],
        "{not valid json"
    );
    db.close().await.expect("memory close");
}

#[tokio::test]
async fn unique_expression_indexes_are_enforced() {
    let db = SqlDatabase::open_memory().await.expect("memory open");
    let duplicate = [
        (
            Collection::Settings,
            "system",
            json!({"category": "system", "value_json": "{}"}),
        ),
        (
            Collection::Shortcuts,
            "volume_up",
            json!({"action": "volume_up", "accelerator": "F1"}),
        ),
        (
            Collection::Repositories,
            "r2",
            json!({"name": "Second", "url": "https://example.test/index.json"}),
        ),
    ];
    db.insert_document(
        Collection::Repositories,
        "r1",
        &json!({"name": "First", "url": "https://example.test/index.json"}),
    )
    .await
    .expect("first repository");
    for (collection, id, document) in duplicate {
        let error = db
            .insert_document(collection, id, &document)
            .await
            .expect_err("unique violation");
        assert!(
            matches!(error, DbError::UniqueConstraint { .. }),
            "{collection:?}: {error}"
        );
    }
    let meta_duplicate = json!({"version": 1});
    let error = db
        .insert_document(Collection::Meta, "other", &meta_duplicate)
        .await
        .expect_err("meta version duplicate");
    assert!(matches!(error, DbError::UniqueConstraint { .. }));

    let pack = |checksum: &str| {
        json!({
            "name": "Pack", "version": "1.0.0", "checksum": checksum,
            "file_path": "pack.zip"
        })
    };
    db.insert_document(Collection::VoicePacks, "p1", &pack("same"))
        .await
        .expect("pack");
    let error = db
        .insert_document(Collection::VoicePacks, "p2", &pack("same"))
        .await
        .expect_err("checksum duplicate");
    assert!(matches!(error, DbError::UniqueConstraint { .. }));
    db.close().await.expect("memory close");
}

#[tokio::test]
async fn raw_sql_cannot_bypass_expression_indexes() {
    let root = tempdir();
    let db = open(root.path()).await;
    close(db).await;
    let connection = direct(&database_path(root.path()));

    // The public API validates id/key agreement, but SQLite must also hold the
    // line if another process or a future adapter writes a document directly.
    connection
        .execute(
            "INSERT INTO repositories (id, doc) VALUES (?1, ?2)",
            rusqlite::params![
                "r1",
                r#"{"name":"One","url":"https://example.test/index.json"}"#
            ],
        )
        .unwrap();
    let error = connection
        .execute(
            "INSERT INTO repositories (id, doc) VALUES (?1, ?2)",
            rusqlite::params![
                "r2",
                r#"{"name":"Two","url":"https://example.test/index.json"}"#
            ],
        )
        .unwrap_err();
    assert!(error.to_string().contains("UNIQUE"));

    connection
        .execute(
            "INSERT INTO installed_voice_packs (id, doc) VALUES (?1, ?2)",
            rusqlite::params![
                "r1:e1",
                r#"{"repository_id":"r1","entry_id":"e1","voice_pack_id":"p1"}"#
            ],
        )
        .unwrap();
    let error = connection
        .execute(
            "INSERT INTO installed_voice_packs (id, doc) VALUES (?1, ?2)",
            rusqlite::params![
                "r1:e1-other",
                r#"{"repository_id":"r1","entry_id":"e1","voice_pack_id":"p2"}"#
            ],
        )
        .unwrap_err();
    assert!(error.to_string().contains("UNIQUE"));

    let bad = connection.execute(
        "INSERT INTO voice_packs (id, doc) VALUES (?1, '[]')",
        rusqlite::params!["bad"],
    );
    assert!(bad.is_err(), "object CHECK must reject a JSON array");
}

#[tokio::test]
async fn newer_schema_is_refused_and_legacy_store_is_untouched() {
    let root = tempdir();
    let db = open(root.path()).await;
    close(db).await;
    write_store(root.path());
    let path = database_path(root.path());
    let connection = direct(&path);
    connection.pragma_update(None, "user_version", 2).unwrap();
    drop(connection);
    let before = fs::read(&path).expect("read database");

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("newer schema must be refused");
    assert!(
        matches!(
            error,
            DbError::NewerSchema {
                found: 2,
                supported: 1
            }
        ),
        "{error}"
    );
    assert_store_present(root.path());
    assert_eq!(
        fs::read(&path).unwrap(),
        before,
        "newer file is not rewritten"
    );

    let connection = direct(&path);
    connection.pragma_update(None, "user_version", 1).unwrap();
    drop(connection);
    let db = open(root.path()).await;
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    assert_store_present(root.path());
    close(db).await;
}

#[tokio::test]
async fn incomplete_sqlite_schema_is_refused() {
    let root = tempdir();
    let connection = direct(&database_path(root.path()));
    connection
        .execute_batch(
            "CREATE TABLE meta (id TEXT, wrong TEXT);\
             PRAGMA user_version = 1;",
        )
        .expect("partial schema");
    drop(connection);

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("partial schema must not be adopted");
    assert!(matches!(error, DbError::IncompleteSchema(_)), "{error}");
}

#[tokio::test]
async fn corrupt_sqlite_is_refused_and_legacy_store_is_untouched() {
    let root = tempdir();
    write_store(root.path());
    fs::write(database_path(root.path()), b"not a sqlite database").expect("corrupt file");
    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("corrupt database");
    assert!(
        matches!(error, DbError::Sqlite(_) | DbError::Io { .. }),
        "{error}"
    );
    assert_store_present(root.path());
    assert_eq!(
        fs::read(database_path(root.path())).unwrap(),
        b"not a sqlite database"
    );
}

#[tokio::test]
async fn legacy_store_is_removed_and_every_unrelated_entry_survives() {
    let root = tempdir();
    write_store(root.path());
    write_sentinels(root.path());

    let db = open(root.path()).await;
    assert_store_absent(root.path());
    assert_sentinels(root.path());
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    assert_eq!(db.count_documents(Collection::Settings).await.unwrap(), 4);
    assert_eq!(db.count_documents(Collection::Shortcuts).await.unwrap(), 8);
    close(db).await;

    let reopened = open(root.path()).await;
    assert_eq!(
        reopened.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    assert_sentinels(root.path());
    close(reopened).await;
}

#[tokio::test]
async fn only_some_legacy_entries_still_reset() {
    let root = tempdir();
    fs::create_dir_all(root.path().join("manifest")).unwrap();
    fs::write(root.path().join("manifest/0001.manifest"), b"data").unwrap();
    fs::write(root.path().join("MIGRATING"), b"marker").unwrap();
    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[tokio::test]
async fn interrupted_reset_resumes_from_the_durable_intent() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_after_delete: Some("manifest".to_owned()),
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("injected deletion failure");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "after_delete:manifest"));
    assert!(!root.path().join("manifest").exists());
    for entry in ["sstables", "wal", "vlog"] {
        assert!(root.path().join(entry).exists());
    }
    assert!(root.path().join("MIGRATING").exists());
    assert_eq!(
        db_state(&database_path(root.path())).as_deref(),
        Some("reset_pending")
    );

    let db = open(root.path()).await;
    assert_store_absent(root.path());
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    assert_eq!(db.count_documents(Collection::Settings).await.unwrap(), 4);
    close(db).await;
}

#[tokio::test]
async fn reset_fault_before_intent_leaves_no_removals_and_retries() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_before_intent: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("injected intent failure");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "before_intent"));
    assert_store_present(root.path());
    assert_eq!(db_state(&database_path(root.path())), None);

    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[tokio::test]
async fn reset_fault_after_intent_leaves_the_intent_durable() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_after_intent: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("injected post-intent failure");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "after_intent"));
    assert_store_present(root.path());
    assert_eq!(
        db_state(&database_path(root.path())).as_deref(),
        Some("reset_pending")
    );

    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[tokio::test]
async fn reset_fault_before_seed_removes_store_but_seeds_only_after_retry() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_before_seed: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("injected seed failure");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "before_seed"));
    assert_store_absent(root.path());
    let path = database_path(root.path());
    assert_eq!(db_state(&path).as_deref(), Some("reset_pending"));
    let count: i64 = direct(&path)
        .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "no settings are seeded before removal succeeds");

    let db = open(root.path()).await;
    assert_eq!(db.count_documents(Collection::Settings).await.unwrap(), 4);
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    close(db).await;
}

#[tokio::test]
async fn reset_fault_after_seed_is_idempotent_on_retry() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_after_seed: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("injected post-seed failure");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "after_seed"));
    assert_store_absent(root.path());
    let path = database_path(root.path());
    assert_eq!(db_state(&path).as_deref(), Some("reset_pending"));
    let count: i64 = direct(&path)
        .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 4);

    let db = open(root.path()).await;
    assert_eq!(db.count_documents(Collection::Settings).await.unwrap(), 4);
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    close(db).await;
}

#[tokio::test]
async fn each_deletion_boundary_resumes_to_a_complete_reset() {
    for boundary in ["manifest", "sstables", "wal", "vlog", "MIGRATING"] {
        for after in [false, true] {
            let root = tempdir();
            write_store(root.path());
            let plan = if after {
                ResetFaultPlan {
                    fail_after_delete: Some(boundary.to_owned()),
                    ..ResetFaultPlan::default()
                }
            } else {
                ResetFaultPlan {
                    fail_before_delete: Some(boundary.to_owned()),
                    ..ResetFaultPlan::default()
                }
            };
            let error = SqlDatabase::open_with_faults(root.path(), plan)
                .await
                .expect_err("injected deletion failure");
            let expected = format!(
                "{}_delete:{boundary}",
                if after { "after" } else { "before" }
            );
            assert!(
                matches!(error, DbError::Reset { ref stage, .. } if stage == &expected),
                "{error}"
            );
            let db = open(root.path()).await;
            assert_store_absent(root.path());
            close(db).await;
        }
    }
}

#[tokio::test]
async fn a_locked_legacy_store_is_refused_then_retried() {
    let root = tempdir();
    write_store(root.path());
    let lock_path = root.path().join("LOCK");
    let lock_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open lock");
    fs4::FileExt::try_lock(&lock_file).expect("hold legacy lock");

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("locked store");
    assert!(matches!(error, DbError::LegacyStoreBusy { .. }), "{error}");
    assert_store_present(root.path());
    assert!(!database_path(root.path()).exists());

    fs4::FileExt::unlock(&lock_file).expect("unlock");
    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[cfg(unix)]
#[tokio::test]
async fn linux_keeps_an_open_file_reachable_but_reset_still_succeeds() {
    let root = tempdir();
    write_store(root.path());
    let held_path = root.path().join("manifest/0001.data");
    let held = fs::File::open(&held_path).expect("hold legacy file");

    let db = open(root.path()).await;
    assert_store_absent(root.path());
    assert!(
        fs::metadata(&held_path).is_err(),
        "unlink removes the directory entry even while a handle is open"
    );
    // The already-open handle remains valid on Unix; that is expected and is
    // why the reset also takes the legacy engine's LOCK rather than relying on
    // unlink semantics.
    drop(held);
    close(db).await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_open_handle_without_delete_sharing_makes_reset_fail_closed() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempdir();
    write_store(root.path());
    let held_path = root.path().join("manifest/0001.data");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&held_path)
        .expect("hold legacy file without sharing");
    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("Windows sharing violation");
    assert!(
        matches!(error, DbError::Io { .. } | DbError::Reset { .. }),
        "{error}"
    );
    assert_store_present(root.path());
    drop(held);
    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[cfg(unix)]
#[tokio::test]
async fn symlinked_store_entry_is_refused_and_outside_data_survives() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("sentinel");
    fs::write(&sentinel, b"outside").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("manifest")).unwrap();
    fs::write(root.path().join("MIGRATING"), b"marker").unwrap();

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("symlinked store entry");
    assert!(
        matches!(error, DbError::UnsafeLegacyEntry { .. }),
        "{error}"
    );
    assert_eq!(fs::read(&sentinel).unwrap(), b"outside");
    assert!(root.path().join("MIGRATING").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn symlinked_database_file_is_refused() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("database-target");
    fs::write(&sentinel, b"outside database").unwrap();
    std::os::unix::fs::symlink(&sentinel, database_path(root.path())).unwrap();

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("symlinked database file");
    assert!(
        matches!(error, DbError::UnsafeDatabasePath { .. }),
        "{error}"
    );
    assert_eq!(fs::read(&sentinel).unwrap(), b"outside database");
}

#[cfg(unix)]
#[tokio::test]
async fn symlinked_lock_file_is_not_followed() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("lock-target");
    fs::write(&sentinel, b"outside lock").unwrap();
    write_store(root.path());
    std::os::unix::fs::symlink(&sentinel, root.path().join("LOCK")).unwrap();

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("symlinked LOCK");
    assert!(
        matches!(error, DbError::UnsafeLegacyEntry { .. }),
        "{error}"
    );
    assert_eq!(fs::read(&sentinel).unwrap(), b"outside lock");
    assert_store_present(root.path());
}

#[cfg(unix)]
#[tokio::test]
async fn nested_symlink_is_refused_before_any_store_removal() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("sentinel");
    fs::write(&sentinel, b"outside").unwrap();
    fs::create_dir(root.path().join("manifest")).unwrap();
    fs::write(root.path().join("manifest/keep"), b"store").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("manifest/link")).unwrap();

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("nested symlink");
    assert!(
        matches!(error, DbError::UnsafeLegacyEntry { .. }),
        "{error}"
    );
    assert_eq!(
        fs::read(root.path().join("manifest/keep")).unwrap(),
        b"store"
    );
    assert_eq!(fs::read(&sentinel).unwrap(), b"outside");
}

#[tokio::test]
async fn spaces_and_non_ascii_in_the_data_directory_work() {
    let parent = tempdir();
    let directory = parent.path().join("gracz ąćęłńóśźż 玩家");
    fs::create_dir_all(&directory).unwrap();
    write_store(&directory);
    let db = open(&directory).await;
    assert_store_absent(&directory);
    assert!(database_path(&directory).is_file());
    upsert(
        &db,
        Collection::Settings,
        "sound",
        &json!({"category": "sound", "value_json": "{\"volume\":9}"}),
    )
    .await;
    close(db).await;
    let db = open(&directory).await;
    assert_eq!(
        doc(&db, Collection::Settings, "sound").await["value_json"],
        "{\"volume\":9}"
    );
    close(db).await;
}

#[tokio::test]
async fn completed_database_is_not_reset_when_legacy_remnants_reappear() {
    let root = tempdir();
    let db = open(root.path()).await;
    let modified = json!({
        "category": "sound",
        "value_json": "{\"preserved\":true}",
        "updated_at": "manual"
    });
    upsert(&db, Collection::Settings, "sound", &modified).await;
    close(db).await;

    write_store(root.path());
    let db = open(root.path()).await;
    assert_store_present(root.path());
    assert_eq!(
        doc(&db, Collection::Settings, "sound").await,
        modified,
        "an initialized SQLite database wins over legacy remnants"
    );
    assert_eq!(
        db.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    close(db).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_pending_state_is_rechecked_under_the_reset_lock() {
    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_after_intent: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("establish reset_pending");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "after_intent"));

    // Suspend the second opener after its first (unlocked) state read has
    // observed `reset_pending`, before it can acquire the reset lock. The
    // retained pending decision must still route through `resume_reset`.
    let (reached_tx, reached_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
    let resume_rx = std::sync::Mutex::new(resume_rx);
    let pause = StartupPause::new(move |point| {
        if point == "existing_state_read" {
            let _ = reached_tx.send(());
            let _ = resume_rx.lock().unwrap().recv();
        }
    });
    let stalled_dir = root.path().to_path_buf();
    let stalled = tokio::spawn(async move {
        SqlDatabase::open_with_faults(
            &stalled_dir,
            ResetFaultPlan {
                pause: Some(pause),
                ..ResetFaultPlan::default()
            },
        )
        .await
    });
    reached_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("stalled opener read the pending state");
    assert_eq!(
        db_state(&database_path(root.path())).as_deref(),
        Some("reset_pending"),
        "the stalled opener paused after observing the durable reset intent"
    );

    // The first opener finishes the pending reset and initializes SQLite.
    let first = open(root.path()).await;
    close(first).await;
    assert_store_absent(root.path());

    // A remnant that appears after initialization must stay untouched when the
    // stalled opener resumes with its stale `reset_pending` decision.
    fs::create_dir_all(root.path().join("manifest")).unwrap();
    fs::write(root.path().join("manifest/after-init"), b"keep").unwrap();

    resume_tx.send(()).unwrap();
    let second = stalled
        .await
        .expect("stalled task")
        .expect("stalled opener resumes");
    assert_eq!(
        second.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    assert_eq!(
        fs::read(root.path().join("manifest/after-init")).unwrap(),
        b"keep",
        "the stale pending decision must not delete post-initialization remnants"
    );
    assert_eq!(
        db_state(&database_path(root.path())).as_deref(),
        Some("initialized")
    );
    close(second).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_fresh_presence_check_is_rechecked_under_the_reset_lock() {
    let root = tempdir();

    // Suspend the second opener after it decided the directory had no SQLite
    // file, before it takes the reset lock.
    let (reached_tx, reached_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
    let resume_rx = std::sync::Mutex::new(resume_rx);
    let pause = StartupPause::new(move |point| {
        if point == "startup_presence" {
            let _ = reached_tx.send(());
            let _ = resume_rx.lock().unwrap().recv();
        }
    });
    let stalled_dir = root.path().to_path_buf();
    let stalled = tokio::spawn(async move {
        SqlDatabase::open_with_faults(
            &stalled_dir,
            ResetFaultPlan {
                pause: Some(pause),
                ..ResetFaultPlan::default()
            },
        )
        .await
    });
    reached_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("stalled opener checked file presence");

    // The first opener creates, initializes and writes a user value.
    let first = open(root.path()).await;
    let marker = json!({
        "category": "sound",
        "value_json": "{\"winner\":\"first\"}",
        "updated_at": "test"
    });
    upsert(&first, Collection::Settings, "sound", &marker).await;
    close(first).await;

    // A legacy remnant appears after initialization, i.e. after the stalled
    // opener's stale "fresh directory" decision.
    fs::write(root.path().join("MIGRATING"), b"late marker").unwrap();

    resume_tx.send(()).unwrap();
    let second = stalled
        .await
        .expect("stalled task")
        .expect("stalled opener resumes");
    assert_eq!(
        fs::read(root.path().join("MIGRATING")).unwrap(),
        b"late marker",
        "the stale fresh decision must not reset a database that now exists"
    );
    assert_eq!(
        doc(&second, Collection::Settings, "sound").await,
        marker,
        "the stalled opener must observe the first opener's initialized database"
    );
    assert_eq!(
        second.diagnostics().await.unwrap().state.as_deref(),
        Some("initialized")
    );
    close(second).await;
}

#[tokio::test]
async fn busy_checkpoint_is_reported_but_the_worker_still_closes() {
    let root = tempdir();
    let db = open(root.path()).await;
    let path = database_path(root.path());
    for index in 0..64 {
        upsert(
            &db,
            Collection::Settings,
            &format!("wal-{index}"),
            &json!({
                "category": format!("wal-{index}"),
                "value_json": "{}",
                "updated_at": "test"
            }),
        )
        .await;
    }

    // A second connection pins a WAL snapshot, so TRUNCATE cannot complete.
    let reader = direct(&path);
    reader.execute_batch("BEGIN").expect("begin reader");
    let pinned: i64 = reader
        .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
        .expect("pin snapshot");
    assert!(pinned >= 64, "the reader must see the committed documents");

    let close_error = db
        .close()
        .await
        .expect_err("busy checkpoint must be reported");
    assert!(
        matches!(close_error, DbError::Checkpoint { ref message } if message.contains("busy")),
        "{close_error}"
    );
    let later_work = db
        .get_document(Collection::Settings, "sound")
        .await
        .expect_err("worker closed");
    assert!(matches!(later_work, DbError::WorkerClosed), "{later_work}");

    reader.execute_batch("COMMIT").expect("release reader");
    drop(reader);

    // The failed truncation did not corrupt or roll back committed data.
    let reopened = open(root.path()).await;
    assert!(
        reopened
            .get_document(Collection::Settings, "wal-63")
            .await
            .unwrap()
            .is_some(),
        "committed data survives an untruncated WAL"
    );
    close(reopened).await;
}

#[tokio::test]
async fn reopen_preserves_documents_and_wal_mode() {
    let root = tempdir();
    let db = open(root.path()).await;
    assert_eq!(db.diagnostics().await.unwrap().journal_mode, "wal");
    let repository = json!({
        "name": "Repo",
        "url": "https://example.test/index.json",
        "added_at": "2026-11-16T00:00:00.000Z",
        "last_refreshed_at": null,
        "enabled": false,
        "future_field": {"retained": true}
    });
    db.insert_document(Collection::Repositories, "r1", &repository)
        .await
        .unwrap();
    close(db).await;

    let db = open(root.path()).await;
    assert_eq!(doc(&db, Collection::Repositories, "r1").await, repository);
    assert_eq!(db.diagnostics().await.unwrap().journal_mode, "wal");
    close(db).await;
}

#[tokio::test]
async fn busy_timeout_waits_the_configured_five_seconds() {
    let root = tempdir();
    let db = open(root.path()).await;
    let path = database_path(root.path());
    let external = direct(&path);
    external
        .execute_batch("BEGIN IMMEDIATE")
        .expect("external writer");

    let started = Instant::now();
    let result = db
        .upsert_document(
            Collection::Settings,
            "system",
            &json!({"category": "system", "value_json": "{}"}),
        )
        .await;
    let elapsed = started.elapsed();
    external.execute_batch("ROLLBACK").expect("release writer");

    let error = result.expect_err("competing writer must surface");
    assert!(
        error.to_string().contains("locked") || error.to_string().contains("busy"),
        "{error}"
    );
    assert!(
        elapsed >= Duration::from_millis(4_500),
        "busy timeout was not applied: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(8),
        "busy timeout overshot: {elapsed:?}"
    );
    close(db).await;
}

#[tokio::test]
async fn close_is_idempotent_and_rejects_later_work() {
    let db = SqlDatabase::open_memory().await.expect("memory open");
    db.close().await.expect("first close");
    db.close().await.expect("second close");
    let error = db
        .get_document(Collection::Settings, "sound")
        .await
        .expect_err("closed worker");
    assert!(matches!(error, DbError::WorkerClosed), "{error}");
}

#[tokio::test]
async fn clone_remains_usable_after_the_original_handle_is_dropped() {
    let root = tempdir();
    let db = open(root.path()).await;
    let clone = db.clone();
    drop(db);
    upsert(
        &clone,
        Collection::Settings,
        "sound",
        &json!({"category": "sound", "value_json": "{\"via\":\"clone\"}"}),
    )
    .await;
    assert_eq!(
        doc(&clone, Collection::Settings, "sound").await["value_json"],
        "{\"via\":\"clone\"}"
    );
    close(clone).await;
}

#[cfg(unix)]
#[tokio::test]
async fn permission_failure_is_recoverable_and_resumes_after_repair() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempdir();
    write_store(root.path());
    let error = SqlDatabase::open_with_faults(
        root.path(),
        ResetFaultPlan {
            fail_after_intent: true,
            ..ResetFaultPlan::default()
        },
    )
    .await
    .expect_err("establish pending state");
    assert!(matches!(error, DbError::Reset { ref stage, .. } if stage == "after_intent"));

    let manifest = root.path().join("manifest");
    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o500)).unwrap();
    // Root can bypass permission bits; do not turn this into a false pass.
    if fs::write(manifest.join(".permission-probe"), b"probe").is_ok() {
        let _ = fs::remove_file(manifest.join(".permission-probe"));
        fs::set_permissions(&manifest, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }

    let error = SqlDatabase::open(root.path())
        .await
        .expect_err("permission failure must be recoverable");
    assert!(
        matches!(error, DbError::Io { .. } | DbError::Reset { .. }),
        "{error}"
    );
    assert_store_present(root.path());
    assert_eq!(
        db_state(&database_path(root.path())).as_deref(),
        Some("reset_pending")
    );

    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o700)).unwrap();
    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}

#[tokio::test]
async fn startup_retry_after_corruption_failure_succeeds_when_repaired() {
    let root = tempdir();
    let path = database_path(root.path());
    fs::write(&path, b"corrupt").unwrap();
    assert!(SqlDatabase::open(root.path()).await.is_err());
    fs::remove_file(&path).unwrap();
    write_store(root.path());
    let db = open(root.path()).await;
    assert_store_absent(root.path());
    close(db).await;
}
