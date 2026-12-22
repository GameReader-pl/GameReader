//! Tests for `summarize_pack_dir`. Kept in `tests.rs` so the validator's
//! other concerns (validate_pack_dir + per-entry checks) live in their
//! own sibling file and stay close to their public API.

use std::fs;

use gr_core::{MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY};

use super::{summarize_pack_dir, validate_pack_dir, PackFolderSummary};

fn write_manifest(dir: &std::path::Path, json: &str) {
    fs::write(dir.join(MANIFEST_ENTRY), json).unwrap();
}

#[test]
fn empty_folder_returns_all_none_and_false() {
    let dir = tempfile::tempdir().unwrap();
    let summary = summarize_pack_dir(dir.path());
    assert!(summary.manifest.is_none());
    assert!(!summary.has_preset);
    assert!(!summary.has_plugin);
    assert!(!summary.has_settings);
}

#[test]
fn manifest_only() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(
        dir.path(),
        r#"{"name":"X","version":"1.0.0","author":"t","tts_engine":"e"}"#,
    );
    let summary = summarize_pack_dir(dir.path());
    let m = summary.manifest.expect("manifest should be Some");
    assert_eq!(m.name, "X");
    assert_eq!(m.version, "1.0.0");
    assert!(m.id.is_none());
    assert!(m.requirements.is_empty());
    assert!(!summary.has_preset);
    assert!(!summary.has_plugin);
    assert!(!summary.has_settings);
}

#[test]
fn preset_plugin_and_settings_detected_by_existence_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PRESET_ENTRY), b"{}").unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), b"junk").unwrap();
    fs::write(dir.path().join(SETTINGS_ENTRY), b"junk").unwrap();
    let summary = summarize_pack_dir(dir.path());
    assert!(summary.has_preset, "preset.json exists → has_preset");
    assert!(summary.has_plugin, "plugin.dll exists → has_plugin");
    assert!(summary.has_settings, "settings.json exists → has_settings");
    assert!(summary.manifest.is_none());
}

#[test]
fn strict_invalid_manifest_still_prefills_all_authoring_fields() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(
        dir.path(),
        r#"{
            "id":"11111111-2222-4333-8444-555555555555",
            "name":"Pack",
            "version":"not-semver",
            "author":"Author",
            "tts_engine":"Engine",
            "locale":"pl-PL",
            "description":"Opis",
            "requirements":[{
                "name":"Mod",
                "description":"Zainstaluj mod",
                "url":"https://example.com/mod"
            }]
        }"#,
    );
    let manifest = summarize_pack_dir(dir.path()).manifest.unwrap();
    assert_eq!(
        manifest.id.as_deref(),
        Some("11111111-2222-4333-8444-555555555555")
    );
    assert_eq!(manifest.version, "not-semver");
    assert_eq!(manifest.locale.as_deref(), Some("pl-PL"));
    assert_eq!(manifest.description.as_deref(), Some("Opis"));
    assert_eq!(manifest.requirements.len(), 1);
    let report = validate_pack_dir(dir.path());
    assert!(report
        .errors
        .iter()
        .any(|issue| { issue.path.as_deref() == Some(MANIFEST_ENTRY) }));
}

#[test]
fn invalid_manifest_json_yields_none_not_an_error() {
    // We deliberately swallow parse errors — the wizard will surface
    // them on the Validation step. The summary is best-effort.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(MANIFEST_ENTRY), b"{ not valid json").unwrap();
    let summary = summarize_pack_dir(dir.path());
    assert!(summary.manifest.is_none());
}

#[test]
fn summary_round_trip_smoke() {
    let dir = tempfile::tempdir().unwrap();
    write_manifest(
        dir.path(),
        r#"{"name":"R","version":"0.1.0","author":"a","tts_engine":"e"}"#,
    );
    fs::write(dir.path().join(PRESET_ENTRY), b"{}").unwrap();
    let summary = summarize_pack_dir(dir.path());
    let json = serde_json::to_string(&summary).unwrap();
    let back: PackFolderSummary = serde_json::from_str(&json).unwrap();
    assert_eq!(back.manifest.unwrap().name, "R");
    assert!(back.has_preset);
}
