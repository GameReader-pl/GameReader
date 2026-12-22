//! Backend for the "Generator indeksu" developer page: reads an existing
//! pack `.zip` off disk and returns everything `buildEntry`
//! (`src/lib/utils/index-entry.ts`) needs to build an `index.json` entry,
//! without requiring a live wizard session for that pack's source folder.

use std::path::PathBuf;

use gr_devtools::{summarize_pack_zip, PackZipSummary};

/// Opens `path` as a pack zip, parses its `manifest.json`, sniffs
/// preset/plugin/cover presence, and blake3-hashes the whole file.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn summarize_pack_zip_file(path: PathBuf) -> Result<PackZipSummary, String> {
    tokio::task::spawn_blocking(move || summarize_pack_zip(&path))
        .await
        .map_err(|e| format!("pack zip summary task panicked: {e}"))?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a minimal but valid pack zip (manifest + preset), mirroring
    /// `tests/repository_pipeline.rs`'s fixture builder — the smallest input
    /// `summarize_pack_zip` will fully process.
    fn build_pack_zip(with_preset: bool) -> Vec<u8> {
        let manifest = serde_json::json!({
            "id": "11111111-2222-3333-4444-555555555555",
            "name": "Test Pack",
            "version": "1.0.0",
            "author": "someone",
            "tts_engine": "ElevenLabs",
            "locale": "pl-PL",
            "has_preset": with_preset,
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
            .unwrap();
        if with_preset {
            zip.start_file("preset.json", opts).unwrap();
            zip.write_all(&serde_json::to_vec(&gr_core::Preset::default()).unwrap())
                .unwrap();
        }
        zip.finish().unwrap();
        buf.into_inner()
    }

    #[tokio::test]
    async fn summarizes_a_valid_pack_zip() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        let bytes = build_pack_zip(true);
        std::fs::write(&zip_path, &bytes).unwrap();

        let summary = summarize_pack_zip_file(zip_path).await.expect("summary");
        assert!(summary.has_preset);
        assert!(!summary.has_plugin);
        assert_eq!(summary.file_size_bytes, bytes.len() as u64);
        assert_eq!(summary.checksum, blake3::hash(&bytes).to_hex().to_string());
    }

    #[tokio::test]
    async fn summarize_pack_zip_file_without_preset_reports_it_absent() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("pack.zip");
        std::fs::write(&zip_path, build_pack_zip(false)).unwrap();

        let summary = summarize_pack_zip_file(zip_path).await.expect("summary");
        assert!(!summary.has_preset);
    }

    #[tokio::test]
    async fn summarize_pack_zip_file_maps_missing_manifest_to_an_error_string() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("empty.zip");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let zip = zip::ZipWriter::new(&mut buf);
            zip.finish().unwrap();
        }
        std::fs::write(&zip_path, buf.into_inner()).unwrap();

        let err = summarize_pack_zip_file(zip_path).await.unwrap_err();
        assert!(err.contains("manifest"), "got: {err}");
    }

    #[tokio::test]
    async fn summarize_pack_zip_file_maps_unreadable_path_to_an_error_string() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist.zip");
        let err = summarize_pack_zip_file(missing).await.unwrap_err();
        assert!(!err.is_empty());
    }
}
