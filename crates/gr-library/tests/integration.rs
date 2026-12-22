use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use async_trait::async_trait;
use gr_core::{
    Name, TtsEngine, Version, VoicePack, VoicePackError, VoicePackId, VoicePackRepository,
    VoicePackSettings,
};
use gr_library::{sidecar_path_for_zip, VoicePackLibrary};

/// Minimal valid `preset.json` body so a test pack embeds an OCR capability
/// (every pack must now embed at least one of preset/plugin).
const SAMPLE_PRESET: &str = r#"{"id":"00000000-0000-0000-0000-000000000000","name":"P","rois":[]}"#;
use serde_json::json;
use tempfile::TempDir;
const SAMPLE_PACK_ID: &str = "11111111-2222-3333-4444-555555555555";

#[path = "pack_author_settings/cases.rs"]
mod pack_author_settings_tests;

#[derive(Debug, Default)]
struct MockRepo {
    inner: Mutex<MockState>,
    fail_delete: Mutex<bool>,
}

#[derive(Debug, Default)]
struct MockState {
    packs: HashMap<VoicePackId, VoicePack>,
    by_checksum: HashMap<String, VoicePackId>,
}

#[async_trait]
impl VoicePackRepository for MockRepo {
    async fn list(&self) -> Result<Vec<VoicePack>, VoicePackError> {
        let state = self.inner.lock().unwrap();
        let mut out: Vec<VoicePack> = state.packs.values().cloned().collect();
        out.sort_by_key(|p| p.checksum.clone());
        Ok(out)
    }

    async fn find_by_id(&self, id: VoicePackId) -> Result<Option<VoicePack>, VoicePackError> {
        Ok(self.inner.lock().unwrap().packs.get(&id).cloned())
    }

    async fn find_by_checksum(&self, checksum: &str) -> Result<Option<VoicePack>, VoicePackError> {
        let state = self.inner.lock().unwrap();
        Ok(state
            .by_checksum
            .get(checksum)
            .and_then(|id| state.packs.get(id).cloned()))
    }

    async fn insert(&self, pack: &VoicePack) -> Result<(), VoicePackError> {
        let mut state = self.inner.lock().unwrap();
        if state.packs.contains_key(&pack.id) {
            return Err(VoicePackError::Constraint(format!(
                "duplicate id {}",
                pack.id
            )));
        }
        state.packs.insert(pack.id, pack.clone());
        state.by_checksum.insert(pack.checksum.clone(), pack.id);
        Ok(())
    }

    async fn delete(&self, id: VoicePackId) -> Result<bool, VoicePackError> {
        if *self.fail_delete.lock().unwrap() {
            return Err(VoicePackError::Database {
                table: "voice_packs",
                message: "simulated delete failure".to_owned(),
            });
        }
        let mut state = self.inner.lock().unwrap();
        if let Some(pack) = state.packs.remove(&id) {
            state.by_checksum.remove(&pack.checksum);
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

fn make_zip(dir: &std::path::Path, manifest: serde_json::Value) -> PathBuf {
    let path = dir.join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
        .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(SAMPLE_PRESET.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

fn make_zip_with_payload(dir: &std::path::Path, payload_bytes: usize) -> PathBuf {
    let path = dir.join("large.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(
        serde_json::to_string(&sample_manifest())
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    zip.start_file("audio/big.bin", opts).unwrap();
    zip.write_all(&vec![0xABu8; payload_bytes]).unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(SAMPLE_PRESET.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

fn sample_manifest() -> serde_json::Value {
    json!({
        "id": SAMPLE_PACK_ID,
        "name": "Nazwa Gry",
        "version": "1.0.0",
        "author": "vux",
        "tts_engine": "ElevenLabs",
        "locale": "pl-PL",
        "has_preset": true,
    })
}

/// Counts `.zip` files anywhere under the `library/` tree (imported packs),
/// ignoring the flat source zips created by the test helpers.
fn count_imported_zip_files(data_dir: &std::path::Path) -> usize {
    fn walk(dir: &std::path::Path, acc: &mut usize) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, acc);
            } else if path.extension().is_some_and(|ext| ext == "zip") {
                *acc += 1;
            }
        }
    }
    let mut count = 0;
    walk(&data_dir.join("library"), &mut count);
    count
}

#[tokio::test]
async fn import_happy_path_creates_zip_and_row() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip(tmp.path(), sample_manifest());

    let pack = lib.import_zip(&zip).await.unwrap();

    assert!(pack.preset.is_some(), "sample pack embeds an OCR preset");
    assert!(pack.plugin.is_none());
    assert_eq!(pack.name, Name::new("Nazwa Gry"));
    assert_eq!(pack.version, Version::parse("1.0.0").unwrap());
    assert_eq!(pack.author, "vux");
    assert_eq!(pack.tts_engine, TtsEngine::new("ElevenLabs"));
    assert!(pack.zip_size_bytes > 0);
    assert!(!pack.checksum.is_empty());

    assert!(
        pack.file_path.starts_with("library/local/voice-packs/"),
        "local import should land under library/local: {}",
        pack.file_path
    );
    let expected_zip = tmp.path().join(&pack.file_path);
    assert!(expected_zip.exists());
    assert_eq!(count_imported_zip_files(tmp.path()), 1);

    let stored = lib.list().await.unwrap();
    assert_eq!(stored, vec![pack]);
}

#[tokio::test]
async fn import_missing_manifest_returns_constraint_error() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip_path = tmp.path().join("pack.zip");
    let f = fs::File::create(&zip_path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("README.txt", opts).unwrap();
    zip.write_all(b"hello").unwrap();
    zip.finish().unwrap();

    let err = lib.import_zip(&zip_path).await.unwrap_err();
    assert!(matches!(err, VoicePackError::MissingManifest), "got: {err}");
    assert_eq!(count_imported_zip_files(tmp.path()), 0);
}

#[tokio::test]
async fn import_invalid_manifest_field_returns_constraint_error() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let mut m = sample_manifest();
    m["version"] = json!("1");
    let zip = make_zip(tmp.path(), m);

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(
            err,
            VoicePackError::InvalidManifest {
                field: "version",
                ..
            }
        ),
        "got: {err}"
    );
    assert_eq!(count_imported_zip_files(tmp.path()), 0);
}

#[tokio::test]
async fn import_duplicate_checksum_is_rejected_and_leaves_no_orphan() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip(tmp.path(), sample_manifest());
    lib.import_zip(&zip).await.unwrap();

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(err, VoicePackError::DuplicateByChecksum(_)),
        "got: {err}"
    );
    assert_eq!(count_imported_zip_files(tmp.path()), 1);
}

#[tokio::test]
async fn remove_deletes_zip_and_row() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip(tmp.path(), sample_manifest());
    let pack = lib.import_zip(&zip).await.unwrap();

    let id = pack.id;
    let zip_path = tmp.path().join(&pack.file_path);
    assert!(zip_path.exists());

    lib.remove(id).await.expect("remove");
    assert!(!zip_path.exists());
    // The pack's leaf folder is cleaned up too.
    assert!(!zip_path.parent().unwrap().exists());
    assert!(lib.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn remove_on_missing_is_idempotent() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    lib.remove(VoicePackId::new())
        .await
        .expect("remove missing");
}

#[tokio::test]
async fn remove_propagates_repo_delete_error_and_leaves_zip() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    *repo.fail_delete.lock().unwrap() = true;
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip(tmp.path(), sample_manifest());
    let pack = lib.import_zip(&zip).await.unwrap();

    let zip_path = tmp.path().join(&pack.file_path);
    assert!(zip_path.exists());

    let err = lib.remove(pack.id).await.expect_err("delete should fail");
    assert!(
        matches!(
            err,
            VoicePackError::Database {
                table: "voice_packs",
                ..
            }
        ),
        "got: {err}"
    );
    assert!(
        zip_path.exists(),
        "zip must remain on disk when the repo delete fails"
    );
}

fn make_zip_with_cover(dir: &std::path::Path, cover_name: &str) -> PathBuf {
    let path = dir.join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(
        serde_json::to_string(&sample_manifest())
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(SAMPLE_PRESET.as_bytes()).unwrap();
    zip.start_file(format!("images/{cover_name}"), opts)
        .unwrap();
    zip.write_all(b"not-really-an-image").unwrap();
    zip.finish().unwrap();
    path
}

#[tokio::test]
async fn import_recognizes_non_jpg_cover_extension() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip_with_cover(tmp.path(), "cover.png");

    let pack = lib.import_zip(&zip).await.unwrap();

    let cover_path = pack.cover_path.expect("cover.png should be recognized");
    assert!(
        cover_path.ends_with("images/cover.png"),
        "got: {cover_path}"
    );
    assert!(tmp.path().join(&cover_path).exists());
}

#[test]
fn insufficient_disk_space_displays_required_and_available() {
    let err = VoicePackError::InsufficientDiskSpace {
        required: 100,
        available: 50,
    };
    let s = err.to_string();
    assert!(s.contains("100") && s.contains("50"), "got: {s}");
}

#[tokio::test]
async fn import_streams_payload_larger_than_copy_buffer() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    // Payload exceeds the 1 MiB streaming buffer, so the copy loop runs many chunks —
    // peak memory stays at the buffer size, not the file size.
    let zip = make_zip_with_payload(tmp.path(), 3 * 1024 * 1024);

    let pack = lib.import_zip(&zip).await.unwrap();

    let stored = tmp.path().join(&pack.file_path);
    assert!(stored.exists());
    assert_eq!(pack.zip_size_bytes, fs::metadata(&stored).unwrap().len());
    assert!(
        pack.zip_size_bytes > 1024 * 1024,
        "expected a multi-chunk payload, got {} bytes",
        pack.zip_size_bytes
    );
    assert!(!pack.checksum.is_empty());
}

#[tokio::test]
async fn import_downloaded_zip_moves_file_without_copy() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let source = make_zip(tmp.path(), sample_manifest());

    let dest_rel = "library/repo-a/voice-packs/entry-1/pack.zip";
    let pack = lib
        .import_downloaded_zip(&source, dest_rel, "deadbeefchecksum")
        .await
        .unwrap();

    assert_eq!(pack.checksum, "deadbeefchecksum");
    assert_eq!(pack.file_path, dest_rel);
    assert!(pack.zip_size_bytes > 0);
    // The downloaded file is moved into place, not copied: the source is gone
    // and exactly one library zip exists (peak disk = one pack, not two).
    assert!(!source.exists(), "source should be moved away");
    assert!(tmp.path().join(dest_rel).exists());
    assert_eq!(count_imported_zip_files(tmp.path()), 1);

    let stored = lib.list().await.unwrap();
    assert_eq!(stored, vec![pack]);
}

#[tokio::test]
async fn import_downloaded_zip_same_checksum_two_repos_are_independent() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);

    // The same content downloaded from two repositories is stored independently
    // (no cross-repo dedup) — two files, two rows.
    let first = make_zip(tmp.path(), sample_manifest());
    let dest_a = "library/repo-a/voice-packs/entry-1/pack.zip";
    let pack_a = lib
        .import_downloaded_zip(&first, dest_a, "shared-checksum")
        .await
        .unwrap();

    let second = make_zip(tmp.path(), sample_manifest());
    let dest_b = "library/repo-b/voice-packs/entry-1/pack.zip";
    let pack_b = lib
        .import_downloaded_zip(&second, dest_b, "shared-checksum")
        .await
        .unwrap();

    assert_ne!(pack_a.id, pack_b.id);
    assert!(tmp.path().join(dest_a).exists());
    assert!(tmp.path().join(dest_b).exists());
    assert_eq!(count_imported_zip_files(tmp.path()), 2);
    assert_eq!(lib.list().await.unwrap().len(), 2);
}

/// Like `make_zip`, but also embeds a minimal `subtitles.json` so
/// `SidecarIndex::build_from_zip` (the eager sidecar build at import) succeeds.
fn make_zip_with_subtitles(dir: &std::path::Path, manifest: serde_json::Value) -> PathBuf {
    let path = dir.join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
        .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(SAMPLE_PRESET.as_bytes()).unwrap();
    zip.start_file("subtitles.json", opts).unwrap();
    zip.write_all(br#"{"entries":[{"id":"subtitle_000001","text":"hello"}]}"#)
        .unwrap();
    zip.finish().unwrap();
    path
}

/// Minimal valid PE header (MZ + PE\0\0 + x64 machine), same byte layout as
/// `gr-core`'s `pe.rs` test fixture — enough for `arch_from_pe` to recognize it.
fn fake_pe_bytes() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x46];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
    bytes
}

/// A plugin-only (HOOK) pack: `plugin.dll` but no `preset.json`.
fn make_zip_with_plugin_only(dir: &std::path::Path, manifest: serde_json::Value) -> PathBuf {
    let path = dir.join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
        .unwrap();
    zip.start_file("plugin.dll", opts).unwrap();
    zip.write_all(&fake_pe_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

#[tokio::test]
async fn import_with_preset_eagerly_builds_sidecar() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip_with_subtitles(tmp.path(), sample_manifest());

    let pack = lib.import_zip(&zip).await.unwrap();

    assert!(pack.preset.is_some(), "sample pack embeds an OCR preset");
    let zip_path = tmp.path().join(&pack.file_path);
    let sidecar = sidecar_path_for_zip(&zip_path);
    assert!(
        sidecar.exists(),
        "expected eagerly built sidecar at {}",
        sidecar.display()
    );
}

#[tokio::test]
async fn import_plugin_only_pack_does_not_eagerly_build_sidecar() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let mut manifest = sample_manifest();
    manifest["has_preset"] = json!(false);
    let zip = make_zip_with_plugin_only(tmp.path(), manifest);

    let pack = lib.import_zip(&zip).await.unwrap();

    assert!(pack.preset.is_none());
    assert!(pack.plugin.is_some());
    let zip_path = tmp.path().join(&pack.file_path);
    let sidecar = sidecar_path_for_zip(&zip_path);
    assert!(
        !sidecar.exists(),
        "plugin-only pack should not eagerly build a sidecar"
    );
}

/// Build a zip with the supplied extra entries (filename, content) on top of
/// the `sample_manifest` + `preset.json` baseline.
fn make_zip_with_extras(dir: &std::path::Path, extras: &[(&str, &[u8])]) -> PathBuf {
    let path = dir.join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(
        serde_json::to_string(&sample_manifest())
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(SAMPLE_PRESET.as_bytes()).unwrap();
    for (name, bytes) in extras {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn settings_with_sound(speed: f32) -> Vec<u8> {
    serde_json::to_vec(&json!({ "sound": { "playback_speed": speed } })).unwrap()
}

#[tokio::test]
async fn import_reads_valid_settings_json_into_pack_row() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let settings_bytes = settings_with_sound(1.3);
    let extras: Vec<(&str, &[u8])> = vec![("settings.json", settings_bytes.as_slice())];
    let zip = make_zip_with_extras(tmp.path(), &extras);

    let pack = lib.import_zip(&zip).await.unwrap();

    let settings = pack
        .settings
        .as_ref()
        .expect("settings.json should populate pack.settings");
    assert_eq!(
        settings.sound.as_ref().and_then(|s| s.playback_speed),
        Some(1.3)
    );
    assert!(settings.hook.is_none());
}

#[tokio::test]
async fn import_with_no_settings_json_stores_none() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let zip = make_zip(tmp.path(), sample_manifest());

    let pack = lib.import_zip(&zip).await.unwrap();
    assert!(pack.settings.is_none());
}

#[tokio::test]
async fn import_with_empty_settings_json_stores_some() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let empty = br#"{}"#;
    let extras: Vec<(&str, &[u8])> = vec![("settings.json", empty.as_slice())];
    let zip = make_zip_with_extras(tmp.path(), &extras);

    let pack = lib.import_zip(&zip).await.unwrap();
    assert!(pack
        .settings
        .as_ref()
        .is_some_and(VoicePackSettings::is_empty));
}

#[tokio::test]
async fn import_rejects_invalid_settings_json() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let bad = br#"{"sound": {"playback_speed": 99.9}}"#;
    let extras: Vec<(&str, &[u8])> = vec![("settings.json", bad.as_slice())];
    let zip = make_zip_with_extras(tmp.path(), &extras);

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(err, VoicePackError::InvalidSettings(_)),
        "got: {err}"
    );
    assert_eq!(
        count_imported_zip_files(tmp.path()),
        0,
        "failed install must not leave a zip on disk"
    );
}

#[tokio::test]
async fn import_rejects_malformed_settings_json() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let bad = br#"not json at all"#;
    let extras: Vec<(&str, &[u8])> = vec![("settings.json", bad.as_slice())];
    let zip = make_zip_with_extras(tmp.path(), &extras);

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(err, VoicePackError::InvalidSettings(_)),
        "got: {err}"
    );
}

#[tokio::test]
async fn import_copies_manifest_description_locale_and_requirements_to_pack() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let mut m = sample_manifest();
    m["locale"] = json!("pl-PL");
    m["tts_voice"] = json!("Brian");
    m["description"] = json!("Pakiet lektora");
    m["requirements"] = json!([{
        "name": "Spolszczenie RDR2",
        "description": "Zainstaluj paczkę spolszczenia",
        "url": "https://example.com/spolszczenie.zip"
    }]);
    let zip = make_zip(tmp.path(), m);

    let pack = lib.import_zip(&zip).await.unwrap();
    assert_eq!(
        pack.manifest_id.to_string(),
        SAMPLE_PACK_ID,
        "manifest_id must be copied from manifest.json's id, not the install-time VoicePackId"
    );
    assert_ne!(
        pack.manifest_id,
        *pack.id.as_uuid(),
        "manifest_id and the install-time id are distinct identities"
    );
    assert_eq!(pack.locale.as_deref(), Some("pl-PL"));
    assert_eq!(pack.tts_voice.as_deref(), Some("Brian"));
    assert_eq!(pack.description.as_deref(), Some("Pakiet lektora"));
    assert_eq!(pack.requirements.len(), 1);
    assert_eq!(pack.requirements[0].name, "Spolszczenie RDR2");
    assert_eq!(
        pack.requirements[0].url.as_deref(),
        Some("https://example.com/spolszczenie.zip")
    );
}

#[tokio::test]
async fn import_drops_legacy_preset_settings_key() {
    // A `preset.json` carrying the old `settings` key must still deserialize
    // (the `settings` field is silently dropped), the install must succeed,
    // and the embedded `Preset` must not surface any overrides from it.
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let legacy_preset = br#"{
        "rois": [{
            "name": "roi",
            "rect": {"x": 0.0, "y": 0.7, "width": 1.0, "height": 0.3},
            "preprocessing": [],
            "strip_speaker_prefix": false
        }],
        "settings": {
            "sound": {"playback_speed": 1.4},
            "ocr": {"match_strategy": "typewriter"}
        }
    }"#;
    // Build a zip manually so we can replace the default preset.json with the
    // legacy one (rather than adding it on top).
    let path = tmp.path().join("pack.zip");
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", opts).unwrap();
    zip.write_all(
        serde_json::to_string(&sample_manifest())
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    zip.start_file("preset.json", opts).unwrap();
    zip.write_all(legacy_preset).unwrap();
    zip.finish().unwrap();

    let pack = lib.import_zip(&path).await.unwrap();
    assert!(pack.preset.is_some(), "legacy preset.json must still parse");
    assert!(
        pack.settings.is_none(),
        "settings should not be sourced from the legacy preset key"
    );
}

#[tokio::test]
async fn import_rejects_manifest_without_locale() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let mut m = sample_manifest();
    m.as_object_mut().unwrap().remove("locale");
    let zip = make_zip(tmp.path(), m);

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(err, VoicePackError::InvalidManifest { ref reason, .. } if reason.contains("locale")),
        "got: {err}"
    );
}

#[tokio::test]
async fn import_rejects_manifest_without_id() {
    let tmp = TempDir::new().unwrap();
    let repo = MockRepo::default();
    let lib = VoicePackLibrary::new(tmp.path(), repo);
    let mut m = sample_manifest();
    m.as_object_mut().unwrap().remove("id");
    let zip = make_zip(tmp.path(), m);

    let err = lib.import_zip(&zip).await.unwrap_err();
    assert!(
        matches!(err, VoicePackError::InvalidManifest { field: "id", .. }),
        "got: {err}"
    );
}
