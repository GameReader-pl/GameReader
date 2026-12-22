use gr_core::{
    AllSettings, DeveloperSettings, LibrarySettings, OcrSettings, OverlaySettings, PackIdentity,
    PackOverrides, PackSoundOverrides, ShortcutAction, ShortcutsSettings, SoundSettings,
    SystemSettings, VoicePack, VoicePackError, VoicePackId, VoicePackSettings,
};
use gr_db::{Collection, Database};

fn sample_pack(id: VoicePackId) -> VoicePack {
    VoicePack {
        id,
        manifest_id: *VoicePackId::new().as_uuid(),
        name: gr_core::Name::new("Nazwa Gry"),
        version: gr_core::Version::parse("1.0.0").unwrap(),
        author: "vux".to_owned(),
        tts_engine: gr_core::TtsEngine::new("ElevenLabs"),
        zip_size_bytes: 1024,
        checksum: "abc123".to_owned(),
        file_path: "voice-packs/abc.zip".to_owned(),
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

#[tokio::test]
async fn fresh_db_seeds_defaults() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let all = db.settings().load_all().await.expect("load_all");

    assert_eq!(all.system, SystemSettings::default());
    assert_eq!(all.sound, SoundSettings::default());
    assert_eq!(all.ocr, OcrSettings::default());
    assert_eq!(all.overlay, OverlaySettings::default());
    assert_eq!(all.developer, DeveloperSettings::default());
    assert_eq!(all.shortcuts, ShortcutsSettings::default());
}

#[tokio::test]
async fn update_sound_then_load_all_reflects_change() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let repo = db.settings();
    let _ = repo.load_all().await.expect("initial load_all");

    let updated = SoundSettings {
        output_device_id: Some("wasapi:stable-endpoint".into()),
        volume: 150,
        // Tempo is tuned per pack; the global fields are pinned to code defaults
        // on save, so a caller-supplied value must not be persisted.
        playback_speed: 1.5,
        max_catch_up_speed: 1.7,
        // Unlimited persists as `null` and must round-trip, not fall back to 3.
        max_queued_clips: None,
        audio_ducking: true,
        mute_level: 75,
        sfx_enabled: true,
        sfx_volume: 70,
    };
    repo.update_sound(updated.clone())
        .await
        .expect("update_sound");

    // Verify the underlying row was written.
    let raw: Option<String> = db
        .fixture()
        .get_document(Collection::Settings, "sound")
        .await
        .expect("raw select")
        .and_then(|doc| {
            doc.get("value_json")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    eprintln!("stored value_json = {raw:?}");
    let expected = SoundSettings {
        playback_speed: SoundSettings::default().playback_speed,
        max_catch_up_speed: SoundSettings::default().max_catch_up_speed,
        ..updated.clone()
    };
    assert_eq!(
        raw.as_deref(),
        Some(serde_json::to_string(&expected).unwrap().as_str())
    );

    let all: AllSettings = repo.load_all().await.expect("load_all");
    assert_eq!(all.sound, expected);
}

#[tokio::test]
async fn out_of_range_volume_fails_validation_on_save() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let repo = db.settings();
    let _ = repo.load_all().await.expect("seed");

    let bad = SoundSettings {
        volume: 250,
        ..SoundSettings::default()
    };
    let err = repo
        .update_sound(bad)
        .await
        .expect_err("volume 250 should be rejected by validate()");

    assert!(
        matches!(err, gr_core::SettingsError::VolumeOutOfRange { value: 250 }),
        "expected SettingsError::VolumeOutOfRange, got {err:?}"
    );
}

#[tokio::test]
async fn ocr_baseline_is_the_code_default() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let all = db.settings().load_all().await.expect("load_all");

    assert_eq!(all.ocr, OcrSettings::default());
}

#[tokio::test]
async fn overlay_settings_round_trip() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let repo = db.settings();

    let overlay = OverlaySettings {
        enabled: false,
        show_branding: false,
        show_rois: false,
        show_volume: false,
        ..OverlaySettings::default()
    };
    repo.update_overlay(overlay.clone())
        .await
        .expect("update_overlay");

    let all = repo.load_all().await.expect("load_all");
    assert_eq!(all.overlay, overlay);
}

#[tokio::test]
async fn malformed_settings_json_heals_to_default_on_load() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let _ = db.settings().load_all().await.expect("seed");

    // Corrupt the sound blob with valid JSON that is not a SoundSettings.
    let mut doc = db
        .fixture()
        .get_document(Collection::Settings, "sound")
        .await
        .expect("sound row")
        .expect("seeded sound row");
    doc["value_json"] = serde_json::json!("{\"garbage\": true}");
    db.fixture()
        .upsert_document(Collection::Settings, "sound", doc)
        .await
        .expect("corrupt sound row");

    let all = db.settings().load_all().await.expect("load_all heals");
    assert_eq!(all.sound, SoundSettings::default());

    let reloaded = db.settings().load_all().await.expect("reload");
    assert_eq!(reloaded.sound, SoundSettings::default());
}

#[tokio::test]
async fn update_each_category_round_trips() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let repo = db.settings();

    let _ = repo.load_all().await.expect("seed");

    let sys = SystemSettings {
        check_updates_automatically: false,
        minimize_to_tray: true,
        ..SystemSettings::default()
    };
    let dev = DeveloperSettings {
        developer_mode: true,
    };

    repo.update_system(sys.clone())
        .await
        .expect("update_system");
    repo.update_developer(dev.clone())
        .await
        .expect("update_developer");

    let all: AllSettings = repo.load_all().await.expect("load_all");
    assert_eq!(all.system, sys);
    assert_eq!(all.developer, dev);
}

#[tokio::test]
async fn system_replay_suppression_false_round_trips() {
    // The frontend can turn the new preference off; the whole-category JSON
    // blob must persist that false rather than healing back to the true
    // default on the next load.
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let repo = db.settings();

    let mut system = repo.load_all().await.expect("seed").system;
    assert!(system.suppress_last_subtitle_replay);
    system.suppress_last_subtitle_replay = false;
    repo.update_system(system.clone())
        .await
        .expect("update_system");

    let reloaded = repo.load_all().await.expect("load_all").system;
    assert_eq!(reloaded, system);
    assert!(!reloaded.suppress_last_subtitle_replay);
}

#[tokio::test]
async fn shortcuts_seed_covers_all_default_variants() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let _ = db.settings().load_shortcuts().await.expect("seed");

    let actions: Vec<String> = db
        .fixture()
        .list_documents(Collection::Shortcuts)
        .await
        .expect("query shortcuts")
        .into_iter()
        .filter_map(|row| {
            row.doc
                .get("action")
                .and_then(|a| a.as_str())
                .map(String::from)
        })
        .collect();
    assert_eq!(actions.len(), ShortcutAction::all().len());
    for action in ShortcutAction::all() {
        assert!(actions.iter().any(|a| a == action.as_str()));
    }
}

#[tokio::test]
async fn shortcuts_session_rebind_round_trips_and_reset_restores_home() {
    let db = Database::open_memory().await.expect("open");
    let repo = db.settings();
    let mut settings = repo.load_shortcuts().await.expect("defaults");
    let session = settings
        .bindings
        .iter_mut()
        .find(|binding| binding.action == ShortcutAction::ShowSession)
        .expect("session binding");
    assert_eq!(session.accelerator, "Home");
    session.accelerator = "F8".into();
    repo.update_shortcuts(settings.clone())
        .await
        .expect("rebind");
    let mut loaded = repo.load_shortcuts().await.expect("reload");
    loaded.ensure_all_actions();
    assert_eq!(loaded, settings);
    assert!(!loaded
        .bindings
        .iter()
        .any(|binding| binding.accelerator == "Home"));
    repo.update_shortcuts(ShortcutsSettings::default())
        .await
        .expect("reset");
    assert_eq!(
        repo.load_shortcuts().await.expect("reset reload"),
        ShortcutsSettings::default()
    );
}

#[tokio::test]
async fn shortcuts_accept_any_action_string_at_db_level() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let res = db
        .fixture()
        .upsert_document(
            Collection::Shortcuts,
            "future_action",
            serde_json::json!({
                "action": "future_action",
                "accelerator": "F9",
                "updated_at": "2026-06-27T10:00:00.000Z",
            }),
        )
        .await;
    assert!(res.is_ok(), "DB must accept any action string; got {res:?}");
}

#[tokio::test]
async fn shortcuts_skip_rebind_round_trips_and_reset_restores_end() {
    let db = Database::open_memory().await.expect("open");
    let repo = db.settings();
    let mut settings = repo.load_shortcuts().await.unwrap();
    let skip = settings
        .bindings
        .iter_mut()
        .find(|b| b.action == ShortcutAction::Skip)
        .unwrap();
    assert_eq!(skip.accelerator, "End");
    skip.accelerator = "F9".into();
    repo.update_shortcuts(settings.clone()).await.unwrap();
    assert_eq!(repo.load_shortcuts().await.unwrap(), settings);
    repo.update_shortcuts(ShortcutsSettings::default())
        .await
        .unwrap();
    let reset = repo.load_shortcuts().await.unwrap();
    assert_eq!(
        reset
            .bindings
            .iter()
            .find(|b| b.action == ShortcutAction::Skip)
            .unwrap()
            .accelerator,
        "End"
    );
}

#[tokio::test]
async fn shortcuts_empty_db_loads_default_bindings() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let shortcuts = db
        .settings()
        .load_shortcuts()
        .await
        .expect("load_shortcuts");
    assert_eq!(shortcuts, ShortcutsSettings::default());
}

#[tokio::test]
async fn shortcuts_duplicate_accelerator_fails_with_conflict() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let _ = db.settings().load_shortcuts().await.expect("seed");

    let mut s = ShortcutsSettings::default();
    s.bindings[0].accelerator = "F1".to_owned();
    s.bindings[1].accelerator = "F1".to_owned();

    let err = db
        .settings()
        .update_shortcuts(s)
        .await
        .expect_err("duplicate accelerator");
    assert!(
        matches!(err, gr_core::SettingsError::ShortcutConflict { .. }),
        "got: {err:?}"
    );
}

#[tokio::test]
async fn shortcuts_persist_then_reload_round_trips() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let _ = db.settings().load_shortcuts().await.expect("seed");

    let mut s = ShortcutsSettings::default();
    s.bindings[0].accelerator = "F1".to_owned();
    s.bindings[1].accelerator = "F2".to_owned();

    db.settings()
        .update_shortcuts(s.clone())
        .await
        .expect("update");

    let reloaded = db.settings().load_shortcuts().await.expect("reload");
    assert_eq!(reloaded, s);
}

#[tokio::test]
async fn voice_packs_insert_list_find_delete_round_trip() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let pack = sample_pack(VoicePackId::new());
    let repo = db.voice_packs();
    repo.insert(&pack).await.expect("insert");

    let listed = repo.list().await.expect("list");
    assert_eq!(listed, vec![pack.clone()]);

    let found = repo.find_by_id(pack.id).await.expect("find_by_id");
    assert_eq!(found, Some(pack.clone()));

    let by_checksum = repo
        .find_by_checksum(&pack.checksum)
        .await
        .expect("find_by_checksum");
    assert_eq!(by_checksum, Some(pack.clone()));

    let deleted = repo.delete(pack.id).await.expect("delete");
    assert!(deleted);

    let listed = repo.list().await.expect("list after delete");
    assert!(listed.is_empty());
}

#[tokio::test]
async fn voice_packs_delete_missing_returns_false() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let deleted = db
        .voice_packs()
        .delete(VoicePackId::new())
        .await
        .expect("delete missing");
    assert!(!deleted);
}

#[tokio::test]
async fn voice_packs_duplicate_id_returns_constraint() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let id = VoicePackId::new();
    let pack = sample_pack(id);
    let repo = db.voice_packs();
    repo.insert(&pack).await.expect("first insert");
    let mut same_id = sample_pack(id);
    same_id.checksum = "different-checksum".to_owned();
    let err = repo.insert(&same_id).await.expect_err("duplicate id");
    assert!(
        matches!(
            err,
            VoicePackError::Database {
                table: "voice_packs",
                ..
            }
        ),
        "got: {err:?}"
    );
}

#[tokio::test]
async fn voice_packs_duplicate_checksum_returns_duplicate_error() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let repo = db.voice_packs();
    let first = sample_pack(VoicePackId::new());
    repo.insert(&first).await.expect("first insert");

    let mut second = sample_pack(VoicePackId::new());
    second.checksum = first.checksum.clone();
    let err = repo.insert(&second).await.expect_err("duplicate checksum");
    assert!(
        matches!(&err, VoicePackError::DuplicateByChecksum(c) if *c == first.checksum),
        "got: {err:?}"
    );
}

#[tokio::test]
async fn voice_pack_persists_settings_and_manifest_fields_roundtrip() {
    use gr_core::{HookMatchStrategy, ManifestRequirement, PackHookOverrides, VoicePackSettings};

    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let mut pack = sample_pack(VoicePackId::new());
    pack.settings = Some(VoicePackSettings {
        sound: Some(gr_core::PackSoundOverrides {
            playback_speed: Some(1.25),
            ..Default::default()
        }),
        ocr: None,
        hook: Some(PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::WholeText),
        }),
    });
    pack.description = Some("Pakiet lektora".to_owned());
    pack.locale = Some("pl-PL".to_owned());
    pack.requirements = vec![ManifestRequirement {
        name: "Spolszczenie RDR2".to_owned(),
        description: "Zainstaluj paczkę spolszczenia".to_owned(),
        url: Some("https://example.com/spolszczenie.zip".to_owned()),
    }];

    db.voice_packs().insert(&pack).await.expect("insert");

    let loaded = db
        .voice_packs()
        .find_by_id(pack.id)
        .await
        .expect("find")
        .expect("present");
    assert_eq!(loaded.settings, pack.settings);
    assert_eq!(loaded.description.as_deref(), Some("Pakiet lektora"));
    assert_eq!(loaded.locale.as_deref(), Some("pl-PL"));
    assert_eq!(loaded.requirements.len(), 1);
    assert_eq!(loaded.requirements[0].name, "Spolszczenie RDR2");
    assert_eq!(
        loaded.requirements[0].url.as_deref(),
        Some("https://example.com/spolszczenie.zip")
    );

    // The library feed must surface these too.
    let items = db
        .repositories()
        .list_library(&gr_core::LibraryQuery {
            repository_ids: Vec::new(),
            search: None,
            sort: gr_core::SortField::Title,
            sort_dir: gr_core::SortDir::Asc,
        })
        .await
        .expect("query");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].description.as_deref(), Some("Pakiet lektora"));
    assert_eq!(items[0].locale.as_deref(), Some("pl-PL"));
    assert_eq!(items[0].requirements.len(), 1);
}

#[tokio::test]
async fn voice_pack_installed_at_is_fixed_millis_rfc3339() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");

    let pack = sample_pack(VoicePackId::new());
    db.voice_packs().insert(&pack).await.expect("insert");

    let id_str = pack.id.to_string();
    let installed_at = db
        .fixture()
        .get_document(Collection::VoicePacks, &id_str)
        .await
        .expect("query installed_at")
        .and_then(|doc| {
            doc.get("installed_at")
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .expect("installed_at string");
    assert_eq!(installed_at.len(), 24, "got {installed_at:?}");
    assert!(installed_at.ends_with('Z') && installed_at.contains('T'));
    assert_eq!(
        &installed_at[19..20],
        ".",
        "millis separator: {installed_at:?}"
    );
    let _ = id_str;
}

#[tokio::test]
async fn voice_pack_list_sorts_by_install_time_with_undated_rows_last() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let mut ids = [VoicePackId::new(), VoicePackId::new(), VoicePackId::new()];
    ids.sort_by_key(ToString::to_string);
    let [undated, earlier, latest] = ids;

    for (id, installed_at) in [
        (latest, Some("2026-12-01T10:00:00.001Z")),
        (earlier, Some("2026-12-01T10:00:00.000Z")),
        (undated, None),
    ] {
        let mut pack = sample_pack(id);
        pack.checksum = id.to_string();
        db.voice_packs().insert(&pack).await.expect("insert");
        let key = id.to_string();
        let mut doc = db
            .fixture()
            .get_document(Collection::VoicePacks, &key)
            .await
            .expect("read pack")
            .expect("pack document");
        if let Some(installed_at) = installed_at {
            doc["installed_at"] = serde_json::json!(installed_at);
        } else {
            doc.as_object_mut().expect("object").remove("installed_at");
        }
        db.fixture()
            .upsert_document(Collection::VoicePacks, &key, doc)
            .await
            .expect("seed install timestamp");
    }

    let packs = db.voice_packs().list().await.expect("list packs");
    let listed_ids: Vec<_> = packs.into_iter().map(|pack| pack.id).collect();
    assert_eq!(listed_ids, [latest, earlier, undated]);
}

#[tokio::test]
async fn shortcuts_unknown_action_string_returns_typed_error() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let _ = db.settings().load_shortcuts().await.expect("seed");

    db.fixture()
        .clear_collection(Collection::Shortcuts)
        .await
        .expect("clear shortcuts");

    db.fixture()
        .upsert_document(
            Collection::Shortcuts,
            "nope",
            serde_json::json!({
                "action": "nope",
                "accelerator": "F1",
                "updated_at": "2026-06-27T10:00:00.000Z",
            }),
        )
        .await
        .expect("create unknown shortcut");

    let err = db
        .settings()
        .load_shortcuts()
        .await
        .expect_err("unknown action should error");
    assert!(
        matches!(err, gr_core::SettingsError::UnknownShortcutAction { ref action } if action == "nope"),
        "got: {err:?}"
    );
}

#[tokio::test]
async fn pack_overrides_save_load_clear_round_trips() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    let empty = db.pack_overrides().load(key).await.expect("load empty");
    assert!(empty.is_empty());

    let overrides = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    let saved = db
        .pack_overrides()
        .save(key, overrides.clone())
        .await
        .expect("save");
    assert_eq!(saved, overrides);

    let loaded = db.pack_overrides().load(key).await.expect("load saved");
    assert_eq!(loaded, overrides);

    db.pack_overrides().clear(key).await.expect("clear");
    let cleared = db.pack_overrides().load(key).await.expect("load cleared");
    assert!(cleared.is_empty());
}

#[tokio::test]
async fn pack_overrides_are_cleared_on_voice_pack_deletion() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let id = VoicePackId::new();
    let pack = sample_pack(id);
    let key = PackIdentity::from_uuid(pack.manifest_id);
    db.voice_packs().insert(&pack).await.expect("insert pack");

    let overrides = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.4),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    db.pack_overrides()
        .save(key, overrides.clone())
        .await
        .expect("save override");

    let deleted = db.voice_packs().delete(id).await.expect("delete pack");
    assert!(deleted);

    // Reinstalling must start from the package defaults.
    let survived = db
        .pack_overrides()
        .load(key)
        .await
        .expect("load after pack delete");
    assert!(survived.is_empty());
}

#[tokio::test]
async fn fresh_install_clears_orphaned_overrides_from_older_versions() {
    let db = Database::open_memory().await.unwrap();
    let pack = sample_pack(VoicePackId::new());
    let key = PackIdentity::from_pack(pack.manifest_id, pack.id);
    db.pack_overrides()
        .save(
            key,
            PackOverrides {
                preset: Some(gr_core::Preset::default()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    db.voice_packs().insert(&pack).await.unwrap();
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
}

#[tokio::test]
async fn failed_duplicate_install_preserves_current_overrides() {
    let db = Database::open_memory().await.unwrap();
    let pack = sample_pack(VoicePackId::new());
    let key = PackIdentity::from_pack(pack.manifest_id, pack.id);
    db.voice_packs().insert(&pack).await.unwrap();
    let overrides = PackOverrides {
        preset: Some(gr_core::Preset::default()),
        ..Default::default()
    };
    db.pack_overrides()
        .save(key, overrides.clone())
        .await
        .unwrap();
    assert!(db.voice_packs().insert(&pack).await.is_err());
    assert_eq!(db.pack_overrides().load(key).await.unwrap(), overrides);
}

#[tokio::test]
async fn reinstall_with_same_manifest_id_starts_without_settings_or_preset() {
    let db = Database::open_memory().await.unwrap();
    let mut pack = sample_pack(VoicePackId::new());
    let key = PackIdentity::from_pack(pack.manifest_id, pack.id);
    db.voice_packs().insert(&pack).await.unwrap();
    let overrides = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.4),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: Some(gr_core::Preset::default()),
    };
    db.pack_overrides().save(key, overrides).await.unwrap();
    db.voice_packs().delete(pack.id).await.unwrap();
    pack.id = VoicePackId::new();
    db.voice_packs().insert(&pack).await.unwrap();
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
}

#[tokio::test]
async fn disk_backed_database_open_bootstraps_and_reports_sound_settings() {
    // `Database::open` (the disk-backed SQLite path used by the desktop
    // binary) is otherwise only exercised by `gr-tauri`'s tests; cover it
    // here too since it's this crate's own connection-lifecycle entry point,
    // along with the `load_sound_settings` convenience wrapper.
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::open(dir.path())
        .await
        .expect("open disk-backed db");
    db.migrate().await.expect("migrate");

    let sound = SoundSettings {
        volume: 42,
        ..SoundSettings::default()
    };
    db.settings()
        .update_sound(sound.clone())
        .await
        .expect("update_sound");

    let loaded = db.load_sound_settings().await.expect("load_sound_settings");
    assert_eq!(loaded, sound);
}

#[tokio::test]
async fn settings_library_round_trips_and_rejects_relative_path() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let repo = db.settings();
    let _ = repo.load_all().await.expect("seed");

    let absolute_library = std::env::temp_dir()
        .join("gamereader-library")
        .display()
        .to_string();
    let lib = LibrarySettings {
        library_path: Some(absolute_library.clone()),
    };
    let saved = repo
        .update_library(lib.clone())
        .await
        .expect("update_library");
    assert_eq!(saved, lib);

    let all = repo.load_all().await.expect("load_all");
    assert_eq!(all.library, lib);

    let bad = LibrarySettings {
        library_path: Some("relative/path".to_owned()),
    };
    let err = repo
        .update_library(bad)
        .await
        .expect_err("relative path should be rejected by validate()");
    assert!(
        matches!(err, gr_core::SettingsError::Constraint(_)),
        "got: {err:?}"
    );
}

#[tokio::test]
async fn settings_trait_methods_delegate_to_inherent_impls() {
    // `SqlSettingsRepository` is normally used through its inherent methods
    // (see `Database::settings()`); `gr-tauri` reaches it through
    // `gr_core::SettingsRepository` static dispatch instead. Drive every
    // trait method through a `dyn` reference so the forwarding impl itself
    // (not just the inherent methods it calls) is exercised — a renamed or
    // mis-forwarded method here would otherwise only break at the `gr-tauri`
    // call site.
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let inner = db.settings();
    let repo: &dyn gr_core::SettingsRepository = &inner;

    let all = repo.load_all().await.expect("trait load_all");
    assert_eq!(all.system, SystemSettings::default());

    let sys = repo
        .update_system(SystemSettings {
            minimize_to_tray: true,
            ..SystemSettings::default()
        })
        .await
        .expect("trait update_system");
    assert!(sys.minimize_to_tray);

    let sound = repo
        .update_sound(SoundSettings {
            volume: 33,
            ..SoundSettings::default()
        })
        .await
        .expect("trait update_sound");
    assert_eq!(sound.volume, 33);

    let overlay = repo
        .update_overlay(OverlaySettings {
            enabled: false,
            ..OverlaySettings::default()
        })
        .await
        .expect("trait update_overlay");
    assert!(!overlay.enabled);

    let dev = repo
        .update_developer(DeveloperSettings {
            developer_mode: true,
        })
        .await
        .expect("trait update_developer");
    assert!(dev.developer_mode);

    let trait_library = std::env::temp_dir()
        .join("gamereader-trait-library")
        .display()
        .to_string();
    let lib = repo
        .update_library(LibrarySettings {
            library_path: Some(trait_library.clone()),
        })
        .await
        .expect("trait update_library");
    assert_eq!(lib.library_path.as_deref(), Some(trait_library.as_str()));

    let mut shortcuts = repo.load_shortcuts().await.expect("trait load_shortcuts");
    shortcuts.bindings[0].accelerator = "F5".to_owned();
    let saved_shortcuts = repo
        .update_shortcuts(shortcuts.clone())
        .await
        .expect("trait update_shortcuts");
    assert_eq!(saved_shortcuts, shortcuts);
}

#[tokio::test]
async fn pack_overrides_corrupt_json_heals_to_default_on_load() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    // Seed a row directly (bypassing `save`) with valid JSON that is not a
    // `PackOverrides` at all.
    db.fixture()
        .upsert_document(
            Collection::PackOverrides,
            &key.to_string(),
            serde_json::json!({
                "pack_identity": key.to_string(),
                "value_json": "{\"garbage\": true}",
                "updated_at": "2026-06-27T10:00:00.000Z",
            }),
        )
        .await
        .expect("seed corrupt row");

    let healed = db.pack_overrides().load(key).await.expect("load heals");
    assert!(healed.is_empty());

    // The heal path re-persists the default, so a second load stays healthy.
    let reloaded = db.pack_overrides().load(key).await.expect("reload");
    assert!(reloaded.is_empty());
}

#[tokio::test]
async fn pack_overrides_invalid_but_parseable_json_heals_to_default_on_load() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    // This parses cleanly into `PackOverrides` but fails `validate()` (speed
    // out of the 0.8..=1.8 bound) — a different failure mode than malformed
    // JSON, and `load` must heal both the same way.
    let invalid = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(99.0),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    db.fixture()
        .upsert_document(
            Collection::PackOverrides,
            &key.to_string(),
            serde_json::json!({
                "pack_identity": key.to_string(),
                "value_json": serde_json::to_string(&invalid).unwrap(),
                "updated_at": "2026-06-27T10:00:00.000Z",
            }),
        )
        .await
        .expect("seed invalid row");

    let healed = db.pack_overrides().load(key).await.expect("load heals");
    assert!(
        healed.is_empty(),
        "invalid blob must heal to default, not error"
    );
}

#[tokio::test]
async fn pack_overrides_save_rejects_invalid_overrides() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    let invalid = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(99.0),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    let err = db
        .pack_overrides()
        .save(key, invalid)
        .await
        .expect_err("out-of-range playback speed must be rejected");
    assert!(
        matches!(err, gr_core::SettingsError::PlaybackSpeedOutOfRange { .. }),
        "got: {err:?}"
    );

    // Nothing was persisted by the rejected save.
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
}

#[tokio::test]
async fn pack_overrides_save_twice_updates_existing_row() {
    // The first `save` for a key hits the `CREATE` branch of `persist`; every
    // subsequent `save` for the same key must hit the "already exists" ->
    // fallback `UPDATE` branch instead of erroring.
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    let first = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.2),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    db.pack_overrides()
        .save(key, first)
        .await
        .expect("first save (create)");

    let second = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.6),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    db.pack_overrides()
        .save(key, second.clone())
        .await
        .expect("second save (update fallback)");

    let loaded = db.pack_overrides().load(key).await.expect("load");
    assert_eq!(loaded, second, "second save must overwrite the first row");
}

#[tokio::test]
async fn pack_overrides_clear_on_missing_key_is_a_noop() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());

    // No row was ever created for this key.
    db.pack_overrides()
        .clear(key)
        .await
        .expect("clearing a never-created row must not error");
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
}

#[tokio::test]
async fn pack_overrides_trait_methods_delegate_to_inherent_impls() {
    let db = Database::open_memory().await.expect("open");
    db.migrate().await.expect("migrate");
    let key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());
    let inner = db.pack_overrides();
    let store: &dyn gr_core::PackOverridesRepository = &inner;

    let overrides = PackOverrides {
        settings: Some(VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.1),
                ..Default::default()
            }),
            ..Default::default()
        }),
        preset: None,
    };
    let saved = store
        .save(key, overrides.clone())
        .await
        .expect("trait save");
    assert_eq!(saved, overrides);

    let loaded = store.load(key).await.expect("trait load");
    assert_eq!(loaded, overrides);

    store.clear(key).await.expect("trait clear");
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
}

#[tokio::test]
async fn deleting_legacy_pack_clears_install_id_overrides_only() {
    let db = Database::open_memory().await.unwrap();
    let mut pack = sample_pack(VoicePackId::new());
    pack.manifest_id = Default::default();
    db.voice_packs().insert(&pack).await.unwrap();
    let key = PackIdentity::from_pack(pack.manifest_id, pack.id);
    let other_key = PackIdentity::from_uuid(*VoicePackId::new().as_uuid());
    let overrides = PackOverrides {
        preset: Some(gr_core::Preset::default()),
        ..Default::default()
    };
    db.pack_overrides()
        .save(key, overrides.clone())
        .await
        .unwrap();
    db.pack_overrides()
        .save(other_key, overrides.clone())
        .await
        .unwrap();
    assert!(db.voice_packs().delete(pack.id).await.unwrap());
    assert!(!db.voice_packs().delete(pack.id).await.unwrap());
    assert!(db.pack_overrides().load(key).await.unwrap().is_empty());
    assert_eq!(
        db.pack_overrides().load(other_key).await.unwrap(),
        overrides
    );
}

/// Swapping two existing accelerators is one whole-set replacement: neither
/// the intermediate state nor a unique-index collision may leak through.
#[tokio::test]
async fn shortcut_key_swap_is_atomic() {
    let db = Database::open_memory().await.expect("open");
    let mut settings = db.settings().load_shortcuts().await.expect("load");
    let first = settings.bindings[0].accelerator.clone();
    let second = settings.bindings[1].accelerator.clone();
    assert_ne!(first, second, "default bindings must be distinct");

    settings.bindings[0].accelerator = second;
    settings.bindings[1].accelerator = first;
    db.settings()
        .update_shortcuts(settings.clone())
        .await
        .expect("swap accelerators");

    assert_eq!(
        db.settings().load_shortcuts().await.expect("reload"),
        settings
    );
}

/// A storage failure while reading settings must surface instead of silently
/// overwriting the row with defaults.
#[tokio::test]
async fn closed_worker_is_a_storage_failure_not_a_settings_heal() {
    let db = Database::open_memory().await.expect("open");
    db.settings().load_all().await.expect("seed settings");
    db.close().await.expect("close worker");

    let err = db
        .settings()
        .load_sound()
        .await
        .expect_err("closed worker must be an error");
    assert!(
        matches!(err, gr_core::SettingsError::Database(_)),
        "got: {err:?}"
    );
}
