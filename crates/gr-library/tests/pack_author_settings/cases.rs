use super::*;
use gr_library::reload_pack_author_settings;

#[tokio::test]
async fn reload_uses_installed_zip_instead_of_stale_row() {
    let tmp = TempDir::new().unwrap();
    let lib = VoicePackLibrary::new(tmp.path(), MockRepo::default());
    let source = make_zip(tmp.path(), sample_manifest());
    let mut pack = lib.import_zip(&source).await.unwrap();
    let expected = pack.preset.clone();
    pack.preset = Some(gr_core::Preset::default());
    pack.settings = Some(VoicePackSettings::default());

    reload_pack_author_settings(tmp.path(), &mut pack).unwrap();

    assert_eq!(pack.preset, expected);
    assert!(
        pack.settings.is_none(),
        "absent settings must clear stale metadata"
    );
}

#[tokio::test]
async fn reload_reads_replacement_zip_at_same_path() {
    let tmp = TempDir::new().unwrap();
    let lib = VoicePackLibrary::new(tmp.path(), MockRepo::default());
    let source = make_zip(tmp.path(), sample_manifest());
    let mut pack = lib.import_zip(&source).await.unwrap();
    let expected = gr_core::Preset::default();
    let file = fs::File::create(tmp.path().join(&pack.file_path)).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("preset.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&serde_json::to_vec(&expected).unwrap())
        .unwrap();
    zip.finish().unwrap();

    reload_pack_author_settings(tmp.path(), &mut pack).unwrap();

    assert_eq!(pack.preset, Some(expected));
}

#[tokio::test]
async fn reload_clears_preset_when_new_archive_has_none() {
    let tmp = TempDir::new().unwrap();
    let lib = VoicePackLibrary::new(tmp.path(), MockRepo::default());
    let source = make_zip(tmp.path(), sample_manifest());
    let mut pack = lib.import_zip(&source).await.unwrap();
    let file = fs::File::create(tmp.path().join(&pack.file_path)).unwrap();
    zip::ZipWriter::new(file).finish().unwrap();

    reload_pack_author_settings(tmp.path(), &mut pack).unwrap();

    assert!(pack.preset.is_none());
}

#[tokio::test]
async fn reload_rejects_corrupt_preset_without_changing_metadata() {
    let tmp = TempDir::new().unwrap();
    let lib = VoicePackLibrary::new(tmp.path(), MockRepo::default());
    let source = make_zip(tmp.path(), sample_manifest());
    let mut pack = lib.import_zip(&source).await.unwrap();
    let expected = pack.preset.clone();
    let file = fs::File::create(tmp.path().join(&pack.file_path)).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("preset.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"invalid json").unwrap();
    zip.finish().unwrap();

    assert!(matches!(
        reload_pack_author_settings(tmp.path(), &mut pack),
        Err(VoicePackError::InvalidPreset(_))
    ));
    assert_eq!(pack.preset, expected);
}
