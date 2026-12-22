use std::io::Write;
use std::path::PathBuf;

use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

use std::fs::{self, File};

use super::build::clip_id_from_name;
use super::*;

const STORED_CLIP: &[u8] = b"OggS-stored-clip-bytes";
// Deliberately compressible so DEFLATE actually shrinks it and the
// stored/compressed sizes differ.
const DEFLATE_CLIP: &[u8] = b"OggS-deflate-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// Write a pack zip with a `subtitles.json` plus one STORED and one DEFLATE
/// clip; return its path so a test can build the sidecar from it.
fn write_pack(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("pack.zip");
    let file = fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);

    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file("subtitles.json", stored).unwrap();
    zip.write_all(
        br#"{"entries":[
            {"id":"subtitle_000001","text":"Gdzie go znajde?"},
            {"id":"subtitle_000002","text":"Ich czas nie nadszedl!"}
        ]}"#,
    )
    .unwrap();

    zip.start_file("audio/subtitle_000001.opus", stored)
        .unwrap();
    zip.write_all(STORED_CLIP).unwrap();

    zip.start_file("audio/subtitle_000002.opus", deflate)
        .unwrap();
    zip.write_all(DEFLATE_CLIP).unwrap();

    zip.finish().unwrap();
    path
}

#[test]
fn clip_id_from_name_matches_only_flat_opus_clips() {
    assert_eq!(
        clip_id_from_name("audio/subtitle_000001.opus").as_deref(),
        Some("subtitle_000001")
    );
    assert_eq!(clip_id_from_name("subtitles.json"), None);
    assert_eq!(clip_id_from_name("manifest.json"), None);
    assert_eq!(clip_id_from_name("audio/"), None);
    assert_eq!(clip_id_from_name("audio/nested/x.opus"), None);
    assert_eq!(clip_id_from_name("audio/x.wav"), None);
}

#[test]
fn build_then_read_clips_roundtrips_stored_and_deflate() {
    let tmp = TempDir::new().unwrap();
    let zip_path = write_pack(&tmp);

    let index = SidecarIndex::build_from_zip(&zip_path, None).unwrap();
    // The deflate clip's stored size must be smaller than its original, proving
    // it really went through DEFLATE (so the read path is exercised, not STORE).
    let (subtitles, locations) = index.into_loaded();
    assert_eq!(subtitles.entries.len(), 2);

    let file = File::open(&zip_path).unwrap();
    let s1 = SubtitleId::new("subtitle_000001");
    let s2 = SubtitleId::new("subtitle_000002");
    let stored = locations.get(&subtitles.entries, &s1).unwrap();
    let deflated = locations.get(&subtitles.entries, &s2).unwrap();
    assert_eq!(deflated.compression, ClipCompression::Deflate);
    assert!(deflated.compressed_size < DEFLATE_CLIP.len() as u64);
    assert_eq!(read_clip(&file, &stored, &s1).unwrap(), STORED_CLIP);
    assert_eq!(read_clip(&file, &deflated, &s2).unwrap(), DEFLATE_CLIP);
}

#[test]
fn write_then_read_roundtrips() {
    let tmp = TempDir::new().unwrap();
    let zip_path = write_pack(&tmp);

    let index = SidecarIndex::build_from_zip(&zip_path, None).unwrap();
    let sidecar = tmp.path().join("index.gri");
    index.write(&sidecar).unwrap();

    let loaded = SidecarIndex::read(&sidecar, None).unwrap().unwrap();
    assert_eq!(loaded, index.into_loaded());
    assert!(SidecarIndex::read(&sidecar, Some("pl")).unwrap().is_none());
    // Absent sidecar -> rebuild (not an error).
    assert!(SidecarIndex::read(&tmp.path().join("missing.gri"), None)
        .unwrap()
        .is_none());
}

#[test]
fn language_sidecar_persists_text_in_that_language() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("pack.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file("subtitles.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(
        r#"{"entries":[{"id":"line","text":"That's how it works","text_pl":"Tak to działa","text_en":"That's how it works"}]}"#
            .as_bytes(),
    )
    .unwrap();
    zip.finish().unwrap();

    let sidecar = tmp.path().join("subtitles.pl.gri");
    SidecarIndex::build_from_zip(&path, Some("pl"))
        .unwrap()
        .write(&sidecar)
        .unwrap();
    let (subtitles, _) = SidecarIndex::read(&sidecar, Some("pl")).unwrap().unwrap();
    let hit = subtitles.find_by_text("Tak to działa").unwrap();
    assert_eq!(hit.text, "Tak to działa");
}

#[test]
fn read_rejects_corrupt_sidecar_without_erroring() {
    let tmp = TempDir::new().unwrap();
    let sidecar = tmp.path().join("index.gri");
    fs::write(&sidecar, b"not a valid postcard payload").unwrap();
    assert!(SidecarIndex::read(&sidecar, None).unwrap().is_none());
}

#[test]
fn sidecar_path_for_zip_is_fixed_sibling_name() {
    let tmp = TempDir::new().unwrap();
    let zip_path = tmp.path().join("weird-name.zip");
    assert_eq!(
        sidecar_path_for_zip(&zip_path),
        tmp.path().join("subtitles.gri")
    );
}
