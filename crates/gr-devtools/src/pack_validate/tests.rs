//! Tests for the pack validator. Self-contained: helpers duplicate the
//! minimum PE / OGG byte patterns needed to exercise the validator
//! without depending on the builder's tests.

use std::fs;
use std::path::Path;

use gr_core::{
    AUDIO_DIR, IMAGES_DIR, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY,
    SUBTITLES_ENTRY,
};

use super::{
    is_allowlisted_root, validate_pack_dir, validate_pack_dir_structural,
    validate_pack_dir_with_progress, PackValidationReport,
};

fn write_audio_opus(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let audio = dir.join(AUDIO_DIR);
    fs::create_dir_all(&audio).unwrap();
    let path = audio.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// Minimal fake Ogg-Opus page: `OggS` capture pattern + version + type + a
/// zero-padded granule/serial/sequence/CRC + a one-segment lacing table +
/// the `OpusHead` marker `infer` looks for at a fixed offset (see
/// `infer::matchers::audio::is_ogg_opus`). `infer` recognises this as
/// `audio/opus`, but no real decoder would accept it as a complete stream —
/// used for the header-only path tests where the in-process decoder is
/// disabled.
fn fake_opus_header() -> Vec<u8> {
    let mut v = vec![0u8; 36];
    v[0..4].copy_from_slice(b"OggS");
    v[4] = 0; // version
    v[5] = 0x02; // header type: beginning of logical stream
                 // granule position (6..14), serial number (14..18), page sequence
                 // number (18..22), CRC checksum (22..26): left zeroed, `infer` doesn't
                 // check them.
    v[26] = 1; // page_segments
    v[27] = 19; // first segment length (a real OpusHead packet is 19 bytes)
    v[28..36].copy_from_slice(b"OpusHead");
    v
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

#[test]
fn missing_folder_is_error() {
    let report = validate_pack_dir(Path::new("Z:/definitely-not-a-real-path-12345"));
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].message.contains("nie jest katalogiem"));
}

#[test]
fn missing_subtitles_is_error() {
    let dir = tempfile::tempdir().unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.message.contains("subtitles.json")),
        "expected missing subtitles error, got {:#?}",
        report.errors
    );
}

#[test]
fn shallow_validation_accepts_header_only_ogg() {
    // Header sniff passes on a fake ogg; without deep decode it is accepted
    // (no per-clip "uszkodzony" error). `validate_pack_dir` is the shallow path.
    let dir = tempfile::tempdir().unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    let report = validate_pack_dir(dir.path());
    assert!(
        !report
            .errors
            .iter()
            .any(|e| e.message.contains("uszkodzony")),
        "shallow validation must not decode clips, got {:#?}",
        report.errors
    );
}

#[test]
fn txt_renamed_ogg_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(SUBTITLES_ENTRY),
        br#"{"entries":[{"id":"a","text":"hi"}]}"#,
    )
    .unwrap();
    write_audio_opus(dir.path(), "a.opus", b"this is just plain text");
    let report = validate_pack_dir(dir.path());
    assert!(
        report.errors.iter().any(|e| e.message.contains("nagłówek")),
        "expected header mismatch error, got {:#?}",
        report.errors
    );
}

#[test]
fn orphan_clip_and_missing_clip_are_warnings() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(SUBTITLES_ENTRY),
        br#"{"entries":[{"id":"in_subs","text":"x"},{"id":"missing","text":"y"}]}"#,
    )
    .unwrap();
    write_audio_opus(dir.path(), "in_subs.opus", &fake_opus_header());
    write_audio_opus(dir.path(), "orphan.opus", &fake_opus_header());
    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.message.contains("napisów nie ma")),
        "expected missing-clip warning, got {:#?}",
        report.warnings
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.message.contains("nie ma wpisu")),
        "expected orphan-clip warning, got {:#?}",
        report.warnings
    );
}

#[test]
fn capability_requirement_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.message.contains("preset.json albo plugin.dll")),
        "expected missing-capability error, got {:#?}",
        report.errors
    );
}

#[test]
fn invalid_dll_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), b"this is not a PE").unwrap();
    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some(PLUGIN_ENTRY)),
        "expected plugin.dll error, got {:#?}",
        report.errors
    );
}

#[test]
fn settings_is_allowlisted_and_validated() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(
        dir.path().join(SETTINGS_ENTRY),
        br#"{"sound":{"playback_speed":1.2},"hook":{"match_strategy":"wholetext"}}"#,
    )
    .unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(is_allowlisted_root(SETTINGS_ENTRY));
    assert!(report.has_settings, "got {:#?}", report.errors);
    assert!(!report
        .warnings
        .iter()
        .any(|issue| { issue.path.as_deref() == Some(SETTINGS_ENTRY) }));
}

#[test]
fn invalid_settings_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(
        dir.path().join(SETTINGS_ENTRY),
        br#"{"ocr":{"capture_interval":50}}"#,
    )
    .unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(!report.has_settings);
    assert!(report.errors.iter().any(|issue| {
        issue.path.as_deref() == Some(SETTINGS_ENTRY)
            && issue.message.contains("ustawienia są nieprawidłowe")
    }));
}

#[test]
fn stray_top_level_file_is_warned() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join("readme.txt"), b"notes").unwrap();
    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.path.as_deref() == Some("readme.txt")),
        "expected readme.txt warning, got {:#?}",
        report.warnings
    );
}

#[test]
fn plugin_arch_round_trip_through_validate() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    let report = validate_pack_dir(dir.path());
    assert!(report.has_plugin, "got {:#?}", report);
    assert!(report.errors.is_empty(), "got {:#?}", report.errors);
}

#[test]
fn strict_manifest_summary_contains_identity_and_requirements() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(
        dir.path().join(MANIFEST_ENTRY),
        br#"{
            "id":"11111111-2222-4333-8444-555555555555",
            "name":"Pack",
            "version":"1.0.0",
            "author":"Author",
            "tts_engine":"Engine",
            "locale":"pl-PL",
            "description":"Opis",
            "requirements":[{"name":"Mod","description":"Install","url":"https://example.com"}]
        }"#,
    )
    .unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(report.errors.is_empty(), "{:#?}", report.errors);
    let manifest = report.manifest.unwrap();
    assert_eq!(
        manifest.id.as_deref(),
        Some("11111111-2222-4333-8444-555555555555")
    );
    assert_eq!(manifest.locale.as_deref(), Some("pl-PL"));
    assert_eq!(manifest.description.as_deref(), Some("Opis"));
    assert_eq!(manifest.requirements.len(), 1);
}

#[test]
fn validation_report_round_trip_smoke() {
    // Smoke test for the Tauri-crossing shape: serialise + deserialise.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    let report = validate_pack_dir(dir.path());
    let json = serde_json::to_string(&report).unwrap();
    let back: PackValidationReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back.has_plugin, report.has_plugin);
    assert_eq!(back.has_settings, report.has_settings);
    assert_eq!(back.subtitle_count, report.subtitle_count);
}

/// Regression test for the plugin.dll header-only read optimisation.
/// `validate_plugin` must validate the PE signature without slurping the
/// whole file into memory — a HOOK plugin can easily be 10-50 MB.
#[test]
fn plugin_dll_validation_is_header_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());

    // Build a fake "DLL" that is 5 MiB — the valid PE header is in the
    // first ~0x46 bytes; the rest is junk. If the validator read the whole
    // file, it would still succeed; the test is asserting it succeeds
    // *fast* (sub-second) and only touches the header.
    let mut bytes = fake_pe();
    bytes.resize(5 * 1024 * 1024, 0xCC);
    fs::write(dir.path().join(PLUGIN_ENTRY), &bytes).unwrap();

    let start = std::time::Instant::now();
    let report = validate_pack_dir(dir.path());
    let elapsed = start.elapsed();
    assert!(report.has_plugin, "got {:#?}", report);
    assert!(report.errors.is_empty(), "got {:#?}", report.errors);
    assert!(
        elapsed.as_millis() < 1000,
        "validation took {elapsed:?} — likely reading whole DLL"
    );
}

/// Regression test for the audio/images extension pre-filter. Files with
/// the wrong extension in `audio/` or `images/` must produce errors/
/// warnings based on the extension alone — the validator never opens them,
/// which is what keeps Windows Defender's real-time scanner from being
/// triggered 1000+ times on a large pack folder.
#[test]
fn audio_extension_mismatch_never_opens_the_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(SUBTITLES_ENTRY),
        br#"{"entries":[{"id":"x","text":"y"}]}"#,
    )
    .unwrap();
    write_audio_opus(dir.path(), "real.opus", &fake_opus_header());
    // Drop a non-ogg in audio/ — must produce WrongExtension without any
    // header read. The filename ".mp3" is enough to short-circuit.
    let audio = dir.path().join(AUDIO_DIR);
    fs::write(audio.join("rogue.mp3"), b"FAKE CONTENT").unwrap();
    // Same idea for a file with no extension at all.
    fs::write(audio.join("rogue_no_ext"), b"FAKE").unwrap();

    let report = validate_pack_dir(dir.path());
    // real.opus validated; rogue files produced errors + skip warnings.
    assert_eq!(report.clip_count, 1);
    let rogue_errs: Vec<_> = report
        .errors
        .iter()
        .filter(|e| e.path.as_deref() == Some("audio/rogue.mp3"))
        .collect();
    let rogue_skips: Vec<_> = report
        .warnings
        .iter()
        .filter(|w| w.path.as_deref() == Some("audio/rogue.mp3"))
        .collect();
    assert_eq!(rogue_errs.len(), 1, "got {:#?}", report);
    assert_eq!(rogue_skips.len(), 1, "got {:#?}", report);
}

#[test]
fn images_extension_mismatch_never_opens_the_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    let images = dir.path().join(IMAGES_DIR);
    fs::create_dir_all(&images).unwrap();
    fs::write(images.join("rogue.txt"), b"NOT AN IMAGE").unwrap();

    let report = validate_pack_dir(dir.path());
    let rogue_warns: Vec<_> = report
        .warnings
        .iter()
        .filter(|w| w.path.as_deref() == Some("images/rogue.txt"))
        .collect();
    assert_eq!(rogue_warns.len(), 1, "got {:#?}", report);
}

/// Verifies the deep audio decode path runs the real in-process `gr-opus`
/// (libopus) decoder (no external tool needed, so this exercises actual
/// decode failure rather than just being plumbed through) and rejects a
/// malformed payload as a clip-level finding.
#[test]
fn deep_path_rejects_malformed_ogg_payload() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    // Plain-text bytes carry the `OggS` prefix so they pass the
    // `infer`-backed header sniff, then fail the in-process decoder.
    let mut bytes = fake_opus_header();
    bytes.extend_from_slice(b"this is not opus");
    write_audio_opus(dir.path(), "x.opus", &bytes);
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert!(
        report
            .errors
            .iter()
            .chain(report.warnings.iter())
            .any(|e| e.path.as_deref() == Some("audio/x.opus")),
        "expected clip-level finding on the bogus ogg, got {:#?}",
        report
    );
}

/// A real, minimal, decodable Ogg/Opus stream — built with `gr-opus` (the
/// same encoder `pack_authoring::clips` uses) rather than hand-rolled bytes,
/// so this actually exercises the happy path through the real libopus
/// decoder instead of just checking it doesn't panic.
fn real_opus_ogg() -> Vec<u8> {
    let silence = vec![0.0f32; 4_800]; // 0.1s @ 48kHz mono
    gr_opus::encode_clip(&silence).expect("opus encode succeeds")
}

/// The deep-decode path must accept a genuinely valid Opus clip as `Ok` —
/// the previous test only proved malformed input is rejected; this one
/// proves the happy path actually works end-to-end (no native FFmpeg
/// install needed to run this in CI, unlike the ffmpeg-next-based version
/// this replaced).
#[test]
fn deep_path_accepts_a_real_opus_clip() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &real_opus_ogg());
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert!(
        !report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some("audio/x.opus")),
        "expected the real Opus clip to decode cleanly, got {:#?}",
        report
    );
    assert_eq!(
        report.clip_count, 1,
        "expected the clip to be counted, got {:#?}",
        report
    );
}

/// The deep pass checks the `OggS` magic upfront before ever calling into
/// `gr-opus` (see `deep_audio::decode_validate_inner`). A `.opus`-named file
/// whose bytes are not an Ogg stream at all must therefore still surface as
/// the "nagłówek" (bad header) finding — not the "uszkodzony" (corrupt
/// payload) one — preserving the pre-existing error taxonomy.
#[test]
fn deep_path_reports_bad_header_not_corrupt_for_non_ogg_body() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", b"plain text, no OggS capture pattern");
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some("audio/x.opus") && e.message.contains("nagłówek")),
        "expected a bad-header finding on the non-ogg body, got {:#?}",
        report
    );
    assert!(
        !report
            .errors
            .iter()
            .any(|e| e.message.contains("uszkodzony")),
        "a non-ogg body is a bad header, not a corrupt payload, got {:#?}",
        report.errors
    );
}

/// The structural depth (used by the build-time guard) must classify clips by
/// extension alone and **never open a clip file** — the wizard's deep pass
/// already decoded every clip, so re-opening here would only duplicate that
/// work and re-burst Windows Defender. Proven by contrast: the shallow
/// (header) path opens and flags a `.opus` whose body is not Ogg; the
/// structural path accepts the same file and still counts it.
#[test]
fn structural_validation_never_opens_clips() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "a.opus", b"definitely not ogg bytes");

    let shallow = validate_pack_dir(dir.path());
    assert!(
        shallow
            .errors
            .iter()
            .any(|e| e.message.contains("nagłówek")),
        "sanity: the shallow path should open and flag the bad header, got {:#?}",
        shallow.errors
    );

    let structural = validate_pack_dir_structural(dir.path());
    assert!(
        !structural
            .errors
            .iter()
            .any(|e| e.message.contains("nagłówek")),
        "structural path must not open clips (no header check), got {:#?}",
        structural.errors
    );
    assert_eq!(
        structural.clip_count, 1,
        "structural path should still count the clip by extension, got {:#?}",
        structural
    );
}

/// The deep audio pass writes one hidden JSON index under the pack root
/// after every successful run. The schema version is recorded so future
/// cache shape changes can be detected and the file treated as empty
/// rather than misread.
#[test]
fn deep_pass_creates_validation_cache_artifact() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &real_opus_ogg());

    validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});

    let cache_path = dir.path().join(super::cache::CACHE_FILE_NAME);
    assert!(
        cache_path.is_file(),
        "expected cache file at {}",
        cache_path.display()
    );
    let raw = fs::read_to_string(&cache_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["version"], 1);
    let entries = parsed["entries"].as_array().expect("entries array");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["path"], "audio/x.opus");
    assert_eq!(entries[0]["is_valid"], true);
    assert!(entries[0]["checksum"].as_str().unwrap().len() == 64);
    assert!(entries[0]["message"].is_null());
}

/// Repeat deep validation reproduces the cached per-clip error/warning
/// without re-decoding the file. The sentinel here is that the file
/// remains bad bytes between runs and the report reproduces the exact
/// "nagłówek" finding the first run produced.
#[test]
fn cache_hit_reproduces_invalid_outcome() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(
        dir.path(),
        "bad.opus",
        b"plain text, no OggS capture pattern",
    );

    let first = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert!(
        first
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some("audio/bad.opus")),
        "sanity: first run reports the bad clip, got {:#?}",
        first.errors
    );

    let second = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert_eq!(
        second.clip_count, first.clip_count,
        "clip_count must match across cached runs"
    );
    assert!(
        second
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some("audio/bad.opus") && e.message.contains("nagłówek")),
        "cached invalid outcome must reproduce the bad-header message, got {:#?}",
        second.errors
    );
    assert_eq!(second.errors.len(), first.errors.len());
    assert_eq!(second.warnings.len(), first.warnings.len());
}

/// A clip whose metadata changes between runs is a cache miss — the deep
/// pass re-decodes the new bytes and writes a fresh entry. Detected by
/// changing the file's contents (which moves mtime) between two runs and
/// verifying the second run's checksum matches the new bytes.
#[test]
fn changed_clip_metadata_is_a_cache_miss() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());

    validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    let before = fs::read_to_string(dir.path().join(super::cache::CACHE_FILE_NAME)).unwrap();
    let before_checksum = before
        .split("\"checksum\": \"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap()
        .to_owned();

    // Sleep a millisecond so the filesystem's mtime granularity moves
    // even on filesystems that round to whole seconds.
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_audio_opus(dir.path(), "x.opus", &real_opus_ogg());

    validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    let after = fs::read_to_string(dir.path().join(super::cache::CACHE_FILE_NAME)).unwrap();
    let after_checksum = after
        .split("\"checksum\": \"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap()
        .to_owned();
    assert_ne!(
        before_checksum, after_checksum,
        "changed clip bytes must refresh the cached checksum"
    );
}

/// Deleted clips are pruned from the refreshed artifact; newly added
/// clips are validated and added.
#[test]
fn cache_prunes_deleted_and_records_added_clips() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "a.opus", &real_opus_ogg());
    write_audio_opus(dir.path(), "b.opus", &real_opus_ogg());

    validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});

    // Drop one clip, add a new one.
    fs::remove_file(dir.path().join(AUDIO_DIR).join("a.opus")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_audio_opus(dir.path(), "c.opus", &real_opus_ogg());

    validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    let raw = fs::read_to_string(dir.path().join(super::cache::CACHE_FILE_NAME)).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let paths: Vec<&str> = parsed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"audio/b.opus"));
    assert!(paths.contains(&"audio/c.opus"));
    assert!(
        !paths.contains(&"audio/a.opus"),
        "deleted clip must be pruned, got {paths:?}"
    );
}

/// The header-only and structural depths must not create or modify the
/// cache — both bypass the deep audio pass entirely.
#[test]
fn header_and_structural_depths_skip_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &real_opus_ogg());

    validate_pack_dir(dir.path());
    validate_pack_dir_structural(dir.path());

    let cache_path = dir.path().join(super::cache::CACHE_FILE_NAME);
    assert!(
        !cache_path.exists(),
        "header/structural depths must not write the cache artifact"
    );
}

/// Validation succeeds when the cache file is missing, malformed, or
/// written by a newer schema — every case must be treated as "no cache"
/// and regenerated by the deep pass.
#[test]
fn cache_ignores_missing_malformed_and_future_schemas() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &real_opus_ogg());
    let cache_path = dir.path().join(super::cache::CACHE_FILE_NAME);

    fs::write(&cache_path, b"not json").unwrap();
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert_eq!(
        report.clip_count, 1,
        "malformed cache must not break validation"
    );

    fs::write(&cache_path, br#"{"version": 9999, "entries": []}"#).unwrap();
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert_eq!(
        report.clip_count, 1,
        "future-version cache must be ignored, not break validation"
    );

    fs::remove_file(&cache_path).unwrap();
    let report = validate_pack_dir_with_progress(dir.path(), true, &|_, _| {});
    assert_eq!(
        report.clip_count, 1,
        "missing cache must be regenerated, not break validation"
    );
    assert!(
        cache_path.is_file(),
        "missing-cache run must write a fresh artifact"
    );
}

/// Cache and uncached runs preserve clip counts, errors, warnings, and the
/// progress total. Both runs publish a terminal `(total, total)` tick after
/// the parallel walkers join, so the last tick a consumer sees is the same
/// whether the clips were decoded or served from the cache.
#[test]
fn cached_and_uncached_runs_share_progress_and_totals() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "a.opus", &real_opus_ogg());
    write_audio_opus(dir.path(), "b.opus", &real_opus_ogg());

    let uncached_progress: std::sync::Arc<std::sync::Mutex<Vec<(u32, u32)>>> = Default::default();
    let cb = uncached_progress.clone();
    let uncached = validate_pack_dir_with_progress(dir.path(), true, &|done, total| {
        cb.lock().unwrap().push((done, total));
    });

    let cached_progress: std::sync::Arc<std::sync::Mutex<Vec<(u32, u32)>>> = Default::default();
    let cb = cached_progress.clone();
    let cached = validate_pack_dir_with_progress(dir.path(), true, &|done, total| {
        cb.lock().unwrap().push((done, total));
    });

    assert_eq!(uncached.clip_count, 2);
    assert_eq!(cached.clip_count, 2);
    assert_eq!(uncached.errors.len(), cached.errors.len());
    assert_eq!(uncached.warnings.len(), cached.warnings.len());

    for (label, progress) in [
        ("uncached", &uncached_progress),
        ("cached", &cached_progress),
    ] {
        let ticks = progress.lock().unwrap();
        assert_eq!(
            ticks.last().copied(),
            Some((2, 2)),
            "{label} run must end at the full (done, total) pair, not merely \
             agree with the other run; ticks were {ticks:?}"
        );
        assert!(
            ticks
                .iter()
                .all(|&(done, total)| done <= total && total == 2),
            "{label} run must report one total for every tick; ticks were {ticks:?}"
        );
    }
}

// --- sniff.rs: branches the extension pre-filter in `dir_files.rs` keeps ---
// unreachable through `validate_pack_dir` (defence in depth per its module
// doc), plus the IoError paths, exercised directly against the module.

#[test]
fn sniff_audio_wrong_extension_is_reported_without_reading_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.mp3");
    fs::write(&path, fake_opus_header()).unwrap();
    assert!(matches!(
        super::sniff::sniff_audio(&path),
        super::sniff::AudioCheck::WrongExtension
    ));
}

#[test]
fn sniff_audio_missing_file_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.opus");
    assert!(matches!(
        super::sniff::sniff_audio(&path),
        super::sniff::AudioCheck::IoError(_)
    ));
}

#[test]
fn sniff_audio_ok_and_bad_header_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let ok_path = dir.path().join("ok.opus");
    fs::write(&ok_path, fake_opus_header()).unwrap();
    assert!(matches!(
        super::sniff::sniff_audio(&ok_path),
        super::sniff::AudioCheck::Ok
    ));

    let bad_path = dir.path().join("bad.opus");
    fs::write(&bad_path, b"definitely not an ogg header").unwrap();
    assert!(matches!(
        super::sniff::sniff_audio(&bad_path),
        super::sniff::AudioCheck::BadHeader
    ));
}

#[test]
fn sniff_image_missing_file_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.png");
    assert!(matches!(
        super::sniff::sniff_image(&path),
        super::sniff::ImageCheck::IoError(_)
    ));
}

/// GIF has a real `infer` mapping, but the validator's allowlist is
/// jpeg/png/webp only — this must be `BadHeader` via the `Some(kind)` arm
/// (a format `infer` *did* recognise, just not an accepted one), unlike the
/// plain-garbage case below which takes the `None` arm.
#[test]
fn sniff_image_rejects_a_recognised_but_unsupported_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cover.gif");
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&[0u8; 16]);
    fs::write(&path, bytes).unwrap();
    assert!(matches!(
        super::sniff::sniff_image(&path),
        super::sniff::ImageCheck::BadHeader
    ));
}

#[test]
fn sniff_image_rejects_unrecognised_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cover.jpg");
    fs::write(&path, b"not an image at all, just plain text").unwrap();
    assert!(matches!(
        super::sniff::sniff_image(&path),
        super::sniff::ImageCheck::BadHeader
    ));
}

#[test]
fn sniff_image_accepts_a_real_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cover.jpg");
    let img =
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([10, 20, 30])));
    let mut file = fs::File::create(&path).unwrap();
    img.write_to(&mut file, image::ImageFormat::Jpeg).unwrap();
    drop(file);
    assert!(matches!(
        super::sniff::sniff_image(&path),
        super::sniff::ImageCheck::Ok
    ));
}

#[test]
fn image_exts_compile_time_check_runs() {
    super::sniff::_ensure_image_exts_compile_time();
}

// --- single_files.rs: preset.json is never written by any test above, and
// the JSON-syntax-error branches (distinct from the schema/semantic-error
// branches) aren't exercised either. ---

#[test]
fn manifest_invalid_json_text_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(dir.path().join(MANIFEST_ENTRY), b"not json at all").unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some(MANIFEST_ENTRY) && e.message.contains("JSON")),
        "expected a JSON-syntax error for manifest.json, got {:#?}",
        report.errors
    );
    assert!(report.manifest.is_none());
}

#[test]
fn manifest_missing_required_field_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    // Valid JSON, but `VoicePackManifest::parse` requires more than a name.
    fs::write(dir.path().join(MANIFEST_ENTRY), br#"{"name":"Test"}"#).unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(
        report.errors.iter().any(|e| {
            e.path.as_deref() == Some(MANIFEST_ENTRY)
                && e.message.contains("manifest jest nieprawidłowy")
        }),
        "expected a manifest-schema error, got {:#?}",
        report.errors
    );
    assert!(report.manifest.is_none());
}

#[test]
fn subtitles_invalid_json_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), b"not json at all").unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());

    let report = validate_pack_dir(dir.path());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some(SUBTITLES_ENTRY)),
        "expected a subtitles parse error, got {:#?}",
        report.errors
    );
}

#[test]
fn valid_preset_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(
        dir.path().join(PRESET_ENTRY),
        br#"{"rois":[{"name":"subtitle-bottom","rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}}]}"#,
    )
    .unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(report.has_preset, "got {:#?}", report.errors);
    assert!(report.errors.is_empty(), "got {:#?}", report.errors);
}

#[test]
fn preset_failing_roi_validation_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    // An empty ROI name fails `RoiPreset::validate`, not JSON parsing.
    fs::write(
        dir.path().join(PRESET_ENTRY),
        br#"{"rois":[{"name":"","rect":{"x":0.0,"y":0.7,"width":1.0,"height":0.3}}]}"#,
    )
    .unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(!report.has_preset);
    assert!(
        report.errors.iter().any(|e| {
            e.path.as_deref() == Some(PRESET_ENTRY)
                && e.message.contains("preset jest nieprawidłowy")
        }),
        "expected a preset validation error, got {:#?}",
        report.errors
    );
}

#[test]
fn preset_invalid_json_text_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(dir.path().join(PRESET_ENTRY), b"not json at all").unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(!report.has_preset);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some(PRESET_ENTRY)),
        "expected a preset JSON-parse error, got {:#?}",
        report.errors
    );
}

#[test]
fn settings_invalid_json_text_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SUBTITLES_ENTRY), br#"{"entries":[]}"#).unwrap();
    write_audio_opus(dir.path(), "x.opus", &fake_opus_header());
    fs::write(dir.path().join(PLUGIN_ENTRY), fake_pe()).unwrap();
    fs::write(dir.path().join(SETTINGS_ENTRY), b"not json at all").unwrap();

    let report = validate_pack_dir(dir.path());
    assert!(!report.has_settings);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.path.as_deref() == Some(SETTINGS_ENTRY) && e.message.contains("JSON")),
        "expected a settings JSON-parse error, got {:#?}",
        report.errors
    );
}

// --- deep_audio.rs: the file-open failure path, never hit through
// `validate_pack_dir_with_progress` because every clip it walks exists. ---

#[test]
fn decode_validate_with_checksum_reports_io_error_for_a_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.opus");
    let (check, checksum) = super::deep_audio::decode_validate_with_checksum(&missing);
    assert!(matches!(check, super::deep_audio::DeepCheck::IoError(_)));
    assert!(checksum.is_none());
}
