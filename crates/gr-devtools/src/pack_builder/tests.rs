use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use blake3::Hasher;
use gr_core::{
    AUDIO_DIR, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY, SUBTITLES_ENTRY,
};

use crate::pack_validate::{validate_pack_dir, PackValidationReport};

use super::{build_pack_from_dir, PackBuildError, PackBuildOutput};

fn write_audio_opus(dir: &Path, name: &str, bytes: &[u8]) {
    let audio = dir.join(AUDIO_DIR);
    fs::create_dir_all(&audio).unwrap();
    fs::write(audio.join(name), bytes).unwrap();
}

/// Minimal fake Ogg-Opus page: `OggS` capture pattern + a one-segment
/// lacing table + the `OpusHead` marker `infer` looks for at a fixed offset
/// (see `pack_validate::tests::fake_opus_header` for the byte-layout
/// rationale) — enough to pass the header sniff without being a real,
/// fully-decodable stream.
fn fake_opus() -> Vec<u8> {
    let mut bytes = vec![0u8; 36];
    bytes[0..4].copy_from_slice(b"OggS");
    bytes[26] = 1; // page_segments
    bytes[27] = 19; // first segment length
    bytes[28..36].copy_from_slice(b"OpusHead");
    bytes
}

fn fake_pe() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x46];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
    bytes
}

fn write_manifest(dir: &Path) {
    fs::write(
        dir.join(MANIFEST_ENTRY),
        br#"{
            "id":"11111111-2222-4333-8444-555555555555",
            "name":"Test Pack",
            "version":"1.0.0",
            "author":"tester",
            "tts_engine":"ElevenLabs",
            "locale":"pl-PL",
            "description":"Pack description",
            "requirements":[{
                "name":"Localization",
                "description":"Install localization",
                "url":"https://example.com/localization"
            }],
            "has_preset":false,
            "has_plugin":true,
            "custom_metadata":{"preserved":true}
        }"#,
    )
    .unwrap();
}

fn make_minimal_dir(dir: &Path) {
    write_manifest(dir);
    fs::write(
        dir.join(SUBTITLES_ENTRY),
        br#"{"entries":[{"id":"a","text":"hi"}]}"#,
    )
    .unwrap();
    write_audio_opus(dir, "a.opus", &fake_opus());
    fs::write(dir.join(PRESET_ENTRY), br#"{"rois":[]}"#).unwrap();
}

fn run_build(dir: &Path) -> PackBuildOutput {
    let out = dir.join("out.zip");
    let progress = |_done: u64, _total: Option<u64>, _files_done: u32, _files_total: u32| {};
    build_pack_from_dir(dir, &out, &progress).unwrap()
}

#[test]
fn rejects_missing_capability() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(dir.path());
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    let out = dir.path().join("out.zip");
    let progress = |_, _, _, _| {};
    let error = build_pack_from_dir(dir.path(), &out, &progress).unwrap_err();
    assert!(matches!(error, PackBuildError::MissingCapability));
    assert!(!out.exists());
}

#[test]
fn rejects_missing_subtitles() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(dir.path());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    let out = dir.path().join("out.zip");
    let progress = |_, _, _, _| {};
    let error = build_pack_from_dir(dir.path(), &out, &progress).unwrap_err();
    assert!(matches!(error, PackBuildError::InvalidLayout(_)));
    assert!(!out.exists());
}

#[test]
fn rejects_missing_manifest() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    let out = dir.path().join("out.zip");
    let progress = |_, _, _, _| {};
    let error = build_pack_from_dir(dir.path(), &out, &progress).unwrap_err();
    assert!(matches!(error, PackBuildError::MissingManifest));
    assert!(!out.exists());
}

#[test]
fn writes_self_contained_zip_with_preserved_metadata_and_resolved_flags() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    let out = dir.path().join("out.zip");
    let result = run_build(dir.path());

    let mut hasher = Hasher::new();
    let bytes = fs::read(&out).unwrap();
    hasher.update(&bytes);
    assert_eq!(result.checksum, hasher.finalize().to_hex().to_string());
    assert_eq!(result.file_size_bytes as usize, bytes.len());

    let file = fs::File::open(&out).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut manifest_text = String::new();
    archive
        .by_name(MANIFEST_ENTRY)
        .unwrap()
        .read_to_string(&mut manifest_text)
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest_text).unwrap();
    assert_eq!(manifest["id"], "11111111-2222-4333-8444-555555555555");
    assert_eq!(manifest["locale"], "pl-PL");
    assert_eq!(manifest["description"], "Pack description");
    assert_eq!(manifest["requirements"][0]["name"], "Localization");
    assert_eq!(manifest["custom_metadata"]["preserved"], true);
    assert_eq!(manifest["has_preset"], true);
    assert_eq!(manifest["has_plugin"], false);

    let mut audio = Vec::new();
    archive
        .by_name(&format!("{AUDIO_DIR}/a.opus"))
        .unwrap()
        .read_to_end(&mut audio)
        .unwrap();
    assert_eq!(audio, fake_opus());
}

#[test]
fn has_plugin_reflects_folder_reality() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    run_build(dir.path());

    let file = fs::File::open(dir.path().join("out.zip")).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut manifest_text = String::new();
    archive
        .by_name(MANIFEST_ENTRY)
        .unwrap()
        .read_to_string(&mut manifest_text)
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest_text).unwrap();
    assert_eq!(manifest["has_plugin"], true);
    assert!(archive.by_name(PLUGIN_ENTRY).is_ok());
}

#[test]
fn settings_are_written_and_included_in_progress_totals() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    fs::write(
        dir.path().join(SETTINGS_ENTRY),
        br#"{"sound":{"playback_speed":1.2},"hook":{"match_strategy":"wholetext"}}"#,
    )
    .unwrap();
    let resolved_manifest =
        super::manifest::resolve_manifest_bytes(dir.path(), true, false).unwrap();
    let expected_bytes = resolved_manifest.len() as u64
        + fs::metadata(dir.path().join(SUBTITLES_ENTRY))
            .unwrap()
            .len()
        + fs::metadata(dir.path().join(PRESET_ENTRY)).unwrap().len()
        + fs::metadata(dir.path().join(SETTINGS_ENTRY)).unwrap().len()
        + fs::metadata(dir.path().join(AUDIO_DIR).join("a.opus"))
            .unwrap()
            .len();
    let progress_events = Mutex::new(Vec::new());
    let progress = |bytes_done, bytes_total, files_done, files_total| {
        progress_events
            .lock()
            .unwrap()
            .push((bytes_done, bytes_total, files_done, files_total));
    };
    let out = dir.path().join("out.zip");
    build_pack_from_dir(dir.path(), &out, &progress).unwrap();

    let events = progress_events.into_inner().unwrap();
    assert_eq!(events[0], (0, Some(expected_bytes), 0, 5));
    assert!(events.iter().all(|event| event.3 == 5));
    assert!(events.iter().any(|event| event.2 == 5));
    let file = fs::File::open(out).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    assert!(archive.by_name(SETTINGS_ENTRY).is_ok());
}

#[test]
fn validation_failure_does_not_create_output() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    fs::write(
        dir.path().join(SETTINGS_ENTRY),
        br#"{"ocr":{"capture_interval":50}}"#,
    )
    .unwrap();
    let out = dir.path().join("out.zip");
    let progress = |_, _, _, _| {};
    let error = build_pack_from_dir(dir.path(), &out, &progress).unwrap_err();
    assert!(matches!(error, PackBuildError::InvalidLayout(_)));
    assert!(!out.exists());
}

#[test]
fn validation_then_build_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    let report: PackValidationReport = validate_pack_dir(dir.path());
    assert!(report.errors.is_empty(), "{:#?}", report.errors);
    run_build(dir.path());
}

#[test]
fn rejects_invalid_manifest_version() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    let path = dir.path().join(MANIFEST_ENTRY);
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["version"] = serde_json::json!("not-semver");
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let out = dir.path().join("out.zip");
    let progress = |_, _, _, _| {};
    let error = build_pack_from_dir(dir.path(), &out, &progress).unwrap_err();
    assert!(matches!(error, PackBuildError::InvalidManifest(_)));
    assert!(!out.exists());
}

/// Every pack entry is streamed through **one** buffer shared across the
/// whole build (see `streams::Copier` for why). That makes stale bytes from
/// a previous, longer entry the obvious failure mode, so this builds a pack
/// whose clips straddle the 1 MiB buffer in both directions — long, short,
/// exactly one buffer, one byte over — and asserts each entry round-trips
/// byte-for-byte. A per-file buffer could not fail this way; a shared one
/// can.
#[test]
fn shared_copy_buffer_never_bleeds_between_entries() {
    const COPY_BUF: usize = 1 << 20;
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());

    // Each clip is a distinct byte pattern so a bleed shows up as content
    // from the wrong file rather than merely a wrong length.
    let sizes = [
        3 * COPY_BUF + 7,
        16,
        COPY_BUF,
        COPY_BUF + 1,
        COPY_BUF - 1,
        1,
    ];
    let clips: Vec<(String, Vec<u8>)> = sizes
        .iter()
        .enumerate()
        .map(|(i, size)| {
            let mut bytes = fake_opus();
            bytes.resize(*size, 0);
            for (offset, byte) in bytes.iter_mut().enumerate().skip(36) {
                *byte = ((offset + i * 31) % 251) as u8;
            }
            let name = format!("clip_{i}.opus");
            write_audio_opus(dir.path(), &name, &bytes);
            (name, bytes)
        })
        .collect();

    run_build(dir.path());

    let file = fs::File::open(dir.path().join("out.zip")).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    for (name, expected) in &clips {
        let mut actual = Vec::new();
        archive
            .by_name(&format!("{AUDIO_DIR}/{name}"))
            .unwrap()
            .read_to_end(&mut actual)
            .unwrap();
        assert_eq!(
            actual.len(),
            expected.len(),
            "{name} came back the wrong length"
        );
        assert!(actual == *expected, "{name} came back with wrong bytes");
    }
}

/// Audio entries take their zip timestamp from the listing `read_dir`
/// already produced rather than a second `metadata()` call per clip. The
/// date still has to be the file's real mtime, not the zip crate's
/// 1980-01-01 fallback.
#[test]
fn audio_entries_carry_the_source_mtime() {
    let dir = tempfile::tempdir().unwrap();
    make_minimal_dir(dir.path());
    run_build(dir.path());

    let file = fs::File::open(dir.path().join("out.zip")).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let entry = archive.by_name(&format!("{AUDIO_DIR}/a.opus")).unwrap();
    assert!(
        entry.last_modified().is_some_and(|dt| dt.year() > 1980),
        "audio entry fell back to the zip crate's default date"
    );
}

// --- types.rs: error Display/conversion + the u32-clamped output shape -----

#[test]
fn pack_build_error_display_variants() {
    assert_eq!(
        PackBuildError::MissingManifest.to_string(),
        "missing required manifest.json"
    );
    assert_eq!(
        PackBuildError::MissingCapability.to_string(),
        "a pack must embed at least one of preset.json or plugin.dll"
    );
    assert_eq!(
        PackBuildError::InvalidManifest("bad".to_owned()).to_string(),
        "invalid manifest: bad"
    );
    assert_eq!(
        PackBuildError::InvalidLayout("bad".to_owned()).to_string(),
        "invalid pack layout: bad"
    );
    assert_eq!(
        PackBuildError::Zip("bad".to_owned()).to_string(),
        "zip error: bad"
    );

    let io_error = super::types::io_err(
        Path::new("x"),
        std::io::Error::new(std::io::ErrorKind::NotFound, "nope"),
    );
    assert!(io_error.to_string().contains("I/O error at"));
    let message: String = io_error.into();
    assert!(message.contains("nope"));
}

#[test]
fn pack_build_output_serde_clamps_file_size_bytes_to_u32() {
    let output = PackBuildOutput {
        checksum: "abc".to_owned(),
        file_size_bytes: u64::MAX,
    };
    let json = serde_json::to_value(&output).unwrap();
    assert_eq!(json["file_size_bytes"], u32::MAX as u64);

    let back: PackBuildOutput = serde_json::from_value(json).unwrap();
    assert_eq!(back.file_size_bytes, u64::from(u32::MAX));
    assert_eq!(back.checksum, "abc");
}
