use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use gr_core::{
    Name, SessionError, SubtitleId, TtsEngine, Version, VoicePack, VoicePackId, VoicePackLoader,
};
use gr_library::ZipVoicePackLoader;
use serde_json::json;
use tempfile::TempDir;

fn write_pack_zip(dir: &Path, id: VoicePackId) {
    let path = dir.join(format!("{id}.zip"));
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    zip.start_file("subtitles.json", opts).unwrap();
    let subtitles = json!({
        "schema_version": "1.0.0",
        "entries": [
            { "id": "subtitle_000001", "text": "Gdzie go znajdę?" },
            { "id": "subtitle_000002", "text": "Ich czas jeszcze nie nadszedł!" },
        ],
    });
    zip.write_all(subtitles.to_string().as_bytes()).unwrap();

    zip.start_file("audio/subtitle_000001.opus", opts).unwrap();
    zip.write_all(b"OggS-fake-audio-bytes").unwrap();

    zip.finish().unwrap();
}

fn sample_pack(id: VoicePackId) -> VoicePack {
    VoicePack {
        id,
        manifest_id: *VoicePackId::new().as_uuid(),
        name: Name::new("Achilles"),
        version: Version::parse("1.0.0").unwrap(),
        author: "vux".to_owned(),
        tts_engine: TtsEngine::new("ElevenLabs"),
        zip_size_bytes: 0,
        checksum: "abc".to_owned(),
        file_path: format!("{id}.zip"),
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
async fn every_legacy_sidecar_and_a_damaged_v5_rebuild_from_the_installed_zip() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(tmp.path(), id);
    let path = tmp.path().join("subtitles.gri");
    let mut stale: Vec<_> = (1..=4u16)
        .map(|version| {
            postcard::to_allocvec(&(
                u32::from_le_bytes(*b"GRI1"),
                version,
                None::<String>,
                [("obsolete", "Old line", "old line")].as_slice(),
                Vec::<u8>::new(),
            ))
            .unwrap()
        })
        .collect();
    stale.push(b"GRI5damaged".to_vec());
    for old in stale {
        fs::write(&path, old).unwrap();
        let loader = ZipVoicePackLoader::new(tmp.path());
        let pack = loader.load(&sample_pack(id)).await.unwrap();
        assert!(pack.subtitles().find_by_text("Old line").is_none());
        let hit = pack.subtitles().find_by_text("Gdzie go znajdę?").unwrap();
        assert_eq!(
            pack.read_clip(&hit.id).await.unwrap(),
            b"OggS-fake-audio-bytes"
        );
        assert!(fs::read(&path).unwrap().starts_with(b"GRI5"));
    }
}

#[tokio::test]
async fn a_failed_zip_rebuild_preserves_the_previous_cache() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    fs::write(tmp.path().join(format!("{id}.zip")), b"invalid ZIP").unwrap();
    let path = tmp.path().join("subtitles.gri");
    fs::write(&path, b"old cache").unwrap();
    let loader = ZipVoicePackLoader::new(tmp.path());
    assert!(loader.load(&sample_pack(id)).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"old cache");
}

#[tokio::test]
async fn loads_subtitles_and_reads_clip_on_demand() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(tmp.path(), id);

    let loader = ZipVoicePackLoader::new(tmp.path());
    let pack = loader.load(&sample_pack(id)).await.unwrap();

    assert_eq!(pack.voice_pack_id(), id);
    assert_eq!(pack.subtitles().entries.len(), 2);

    let matched = pack.subtitles().find_by_text("gdzie go znajdę?").unwrap();
    let bytes = pack.read_clip(&matched.id).await.unwrap();
    assert_eq!(bytes, b"OggS-fake-audio-bytes");
}

#[tokio::test]
async fn read_clip_missing_returns_missing_clip() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(tmp.path(), id);

    let loader = ZipVoicePackLoader::new(tmp.path());
    let pack = loader.load(&sample_pack(id)).await.unwrap();

    let err = pack
        .read_clip(&SubtitleId::new("subtitle_999999"))
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::MissingClip(_)), "got: {err}");
}

#[tokio::test]
async fn load_missing_zip_returns_load_error() {
    let tmp = TempDir::new().unwrap();
    let loader = ZipVoicePackLoader::new(tmp.path());
    // `Arc<dyn LoadedVoicePack>` is not Debug, so match instead of `unwrap_err()`.
    let result = loader.load(&sample_pack(VoicePackId::new())).await;
    assert!(matches!(result, Err(SessionError::Load(_))));
}

#[tokio::test]
async fn second_load_returns_cached_instance() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(tmp.path(), id);

    let loader = ZipVoicePackLoader::new(tmp.path());
    let first = loader.load(&sample_pack(id)).await.unwrap();
    let second = loader.load(&sample_pack(id)).await.unwrap();
    assert!(
        Arc::ptr_eq(&first, &second),
        "an unchanged pack file must return the same cached Arc (no re-parse)"
    );
}

#[tokio::test]
async fn relocate_points_future_loads_at_the_new_root_and_drops_the_cache() {
    let old_root = TempDir::new().unwrap();
    let new_root = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(old_root.path(), id);

    let loader = ZipVoicePackLoader::new(old_root.path());
    let first = loader.load(&sample_pack(id)).await.unwrap();

    // Simulate a completed library move: the file now lives under `new_root`
    // instead of `old_root`.
    fs::rename(
        old_root.path().join(format!("{id}.zip")),
        new_root.path().join(format!("{id}.zip")),
    )
    .unwrap();

    // Before relocating, the loader still resolves against the old root —
    // `load` stats the file before ever consulting the cache, so the moved
    // file surfaces as a load error rather than silently serving `first`
    // from the (now stale) cache.
    let stale = loader.load(&sample_pack(id)).await;
    assert!(matches!(stale, Err(SessionError::Load(_))));

    loader.relocate(new_root.path());

    // After relocating, the stale cache entry (which points at the old,
    // now-nonexistent absolute path) must be gone, and the load must resolve
    // against the new root instead.
    let after = loader.load(&sample_pack(id)).await.unwrap();
    assert!(
        !Arc::ptr_eq(&first, &after),
        "relocate must drop the old cache entry, not keep serving it"
    );
    assert_eq!(after.subtitles().entries.len(), 2);
}

#[tokio::test]
async fn relocate_to_a_root_without_the_pack_surfaces_a_load_error() {
    let old_root = TempDir::new().unwrap();
    let empty_root = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(old_root.path(), id);

    let loader = ZipVoicePackLoader::new(old_root.path());
    loader.load(&sample_pack(id)).await.unwrap();

    loader.relocate(empty_root.path());

    let result = loader.load(&sample_pack(id)).await;
    assert!(matches!(result, Err(SessionError::Load(_))));
}

#[tokio::test]
async fn modified_pack_file_bypasses_in_memory_cache_but_reuses_stale_sidecar() {
    let tmp = TempDir::new().unwrap();
    let id = VoicePackId::new();
    write_pack_zip(tmp.path(), id);

    let loader = ZipVoicePackLoader::new(tmp.path());
    let first = loader.load(&sample_pack(id)).await.unwrap();

    // Rewrite the pack file so its size + mtime change; the in-memory
    // (size+mtime-keyed) cache correctly detects this and re-opens rather than
    // reusing `first`'s Arc. The on-disk sidecar itself is not content-validated
    // against the new zip bytes: packs are never mutated in place through the
    // app's own import/remove flows (each install gets its own unique folder),
    // so a zip changing under an existing `file_path` is treated as external
    // tampering, not a case the loader guards against — the stale sidecar from
    // the original content is served as-is.
    std::thread::sleep(std::time::Duration::from_millis(10));
    let path = tmp.path().join(format!("{id}.zip"));
    let f = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("subtitles.json", opts).unwrap();
    zip.write_all(
        json!({ "entries": [ { "id": "subtitle_000001", "text": "Changed" } ] })
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    zip.finish().unwrap();

    let second = loader.load(&sample_pack(id)).await.unwrap();
    assert!(
        !Arc::ptr_eq(&first, &second),
        "a changed pack file must bypass the in-memory cache, not be served from it"
    );
    assert_eq!(
        second.subtitles().entries.len(),
        2,
        "the on-disk sidecar is reused as-is, still describing the original content"
    );
}
