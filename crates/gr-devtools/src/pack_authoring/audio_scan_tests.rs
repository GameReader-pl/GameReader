use super::{
    audio_options::{AudioImportOptions, AudioMappingMode},
    audio_scan::plan_audio_import,
    subtitles_io::{subtitles_from_lines, write_pack_subtitles},
};
use std::{fs, path::Path};

fn setup(dir: &Path, names: &[&str]) {
    fs::create_dir(dir.join("sources")).unwrap();
    for name in names {
        fs::write(dir.join("sources").join(name), b"source").unwrap();
    }
    write_pack_subtitles(dir, &subtitles_from_lines("First\nSecond\nThird", None)).unwrap();
}

#[test]
fn sequential_pairing_uses_natural_order_and_preserves_json_ids() {
    let dir = tempfile::tempdir().unwrap();
    setup(
        dir.path(),
        &["output1 (10).mp3", "output1 (1).mp3", "output1 (2).opus"],
    );
    let mut rows = subtitles_from_lines("First\nSecond\nThird", None);
    rows[0].id = "custom_id".into();
    write_pack_subtitles(dir.path(), &rows).unwrap();
    let options = AudioImportOptions {
        mapping: AudioMappingMode::Order,
        ..Default::default()
    };
    let plan = plan_audio_import(
        dir.path(),
        &[dir.path().join("sources")],
        &options,
        &|_, _| {},
    )
    .unwrap();
    assert!(plan.items[0].source.ends_with("output1 (1).mp3"));
    assert_eq!(plan.items[0].id, "custom_id");
    assert!(plan.items[0].trim_silence);
    assert!(plan.items[1].trim_silence);
    assert_eq!(plan.summary.matched, 3);
}

#[test]
fn count_mismatch_and_duplicate_ids_are_not_silently_imported() {
    let dir = tempfile::tempdir().unwrap();
    setup(
        dir.path(),
        &["subtitle_0000001.wav", "subtitle_0000001.mp3"],
    );
    let paths = [dir.path().join("sources")];
    let exact = plan_audio_import(
        dir.path(),
        &paths,
        &AudioImportOptions::default(),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(exact.summary.problems.len(), 1);
    let options = AudioImportOptions {
        mapping: AudioMappingMode::Order,
        ..Default::default()
    };
    let sequential = plan_audio_import(dir.path(), &paths, &options, &|_, _| {}).unwrap();
    assert_eq!(sequential.summary.problems.len(), 1);
}

#[test]
fn overlapping_source_selection_is_deduplicated() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path(), &["subtitle_0000001.wav"]);
    let sources = dir.path().join("sources");
    let plan = plan_audio_import(
        dir.path(),
        &[sources.clone(), sources.join("subtitle_0000001.wav")],
        &AudioImportOptions::default(),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(plan.summary.scanned, 1);
    assert_eq!(plan.items.len(), 1);
}

#[test]
fn fingerprint_is_stable_with_languages_and_changes_with_sources_and_options() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path(), &["subtitle_0000001.wav"]);
    let mut entries = subtitles_from_lines("Hello", None);
    for language in ["text_pl", "text_en", "text_de"] {
        entries[0].texts.insert(language.into(), language.into());
    }
    write_pack_subtitles(dir.path(), &entries).unwrap();
    let scan = |options: &AudioImportOptions| {
        plan_audio_import(
            dir.path(),
            &[dir.path().join("sources")],
            options,
            &|_, _| {},
        )
        .unwrap()
        .summary
        .fingerprint
    };
    let options = AudioImportOptions::default();
    let first = scan(&options);
    for _ in 0..10 {
        assert_eq!(first, scan(&options));
    }
    assert_ne!(
        first,
        scan(&AudioImportOptions {
            trim_silence: Some(false),
            ..options.clone()
        })
    );
    fs::write(
        dir.path().join("sources/subtitle_0000001.wav"),
        b"changed source",
    )
    .unwrap();
    assert_ne!(first, scan(&options));
}

#[test]
fn opus_trim_forces_reencoding_of_an_existing_clip() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path(), &["subtitle_0000001.opus"]);
    fs::create_dir(dir.path().join("audio")).unwrap();
    fs::write(dir.path().join("audio/subtitle_0000001.opus"), b"existing").unwrap();
    let scan = |options| {
        plan_audio_import(
            dir.path(),
            &[dir.path().join("sources")],
            &options,
            &|_, _| {},
        )
        .unwrap()
    };
    assert_eq!(
        scan(AudioImportOptions::default()).summary.already_current,
        1
    );
    let plan = scan(AudioImportOptions {
        trim_silence: Some(true),
        ..Default::default()
    });
    assert_eq!(plan.summary.to_transcode, 1);
    assert!(plan.items[0].trim_silence);
}

/// The wizard's "pack already imported, tick Usuń ciszę" path scans the pack's
/// own `audio/` folder, because the original source files are gone. Everything
/// found is already `.opus` and already current, so only an explicit
/// `trim_silence: Some(true)` turns that into work — which is exactly why the
/// checkbox must not be silently reset to the format default.
#[test]
fn scanning_the_pack_audio_folder_reprocesses_every_clip_when_trimming() {
    let dir = tempfile::tempdir().unwrap();
    setup(
        dir.path(),
        &["subtitle_0000001.opus", "subtitle_0000002.opus"],
    );
    fs::create_dir(dir.path().join("audio")).unwrap();
    for name in ["subtitle_0000001.opus", "subtitle_0000002.opus"] {
        fs::write(dir.path().join("audio").join(name), b"existing").unwrap();
    }
    let audio_dir = dir.path().join("audio");

    let idle = plan_audio_import(
        dir.path(),
        std::slice::from_ref(&audio_dir),
        &AudioImportOptions::default(),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(idle.summary.to_transcode, 0);
    assert_eq!(idle.summary.already_current, 2);

    let plan = plan_audio_import(
        dir.path(),
        &[audio_dir],
        &AudioImportOptions {
            trim_silence: Some(true),
            ..Default::default()
        },
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(plan.summary.matched, 2);
    assert_eq!(plan.summary.to_transcode, 2);
    assert_eq!(plan.summary.overwrite_count, 2);
    assert!(plan.items.iter().all(|item| item.trim_silence));
}

#[test]
fn txt_bom_and_blank_lines_do_not_shift_generated_entries() {
    let rows = subtitles_from_lines("\u{feff}First\r\n\r\nSecond\n", None);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "First");
    assert_eq!(rows[1].id, "subtitle_0000002");
}

#[test]
fn single_silence_choice_defaults_to_source_formats_and_overrides_the_whole_batch() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path(), &["subtitle_0000001.opus"]);
    let paths = [dir.path().join("sources")];
    let scan = |trim_silence| {
        plan_audio_import(
            dir.path(),
            &paths,
            &AudioImportOptions {
                trim_silence,
                ..Default::default()
            },
            &|_, _| {},
        )
        .unwrap()
    };
    let opus = scan(None);
    assert!(!opus.summary.trim_silence);
    assert!(!opus.items[0].trim_silence);
    fs::write(paths[0].join("subtitle_0000002.mp3"), b"source").unwrap();
    let mixed = scan(None);
    assert!(mixed.summary.trim_silence);
    assert!(mixed.items.iter().all(|item| item.trim_silence));
    let disabled = scan(Some(false));
    assert!(!disabled.summary.trim_silence);
    assert!(disabled.items.iter().all(|item| !item.trim_silence));
}
