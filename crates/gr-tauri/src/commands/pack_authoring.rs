use std::path::PathBuf;

use gr_core::VoicePackSettings;
use gr_devtools::{
    read_pack_settings as read_pack_settings_impl, set_pack_cover as set_pack_cover_impl,
    write_pack_manifest as write_pack_manifest_impl,
    write_pack_settings as write_pack_settings_impl, CoverCrop, CoverFormat, ManifestSummary,
    PackManifestInput,
};

#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn write_pack_manifest(
    dir: PathBuf,
    input: PackManifestInput,
) -> Result<ManifestSummary, String> {
    match tokio::task::spawn_blocking(move || write_pack_manifest_impl(&dir, input)).await {
        Ok(value) => value.map_err(|e| e.to_string()),
        Err(e) => Err(format!("pack authoring task panicked: {e}")),
    }
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_pack_settings(dir: PathBuf) -> Result<Option<VoicePackSettings>, String> {
    match tokio::task::spawn_blocking(move || read_pack_settings_impl(&dir)).await {
        Ok(value) => value.map_err(|e| e.to_string()),
        Err(e) => Err(format!("pack authoring task panicked: {e}")),
    }
}

#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(settings), err)]
pub async fn write_pack_settings(dir: PathBuf, settings: VoicePackSettings) -> Result<(), String> {
    match tokio::task::spawn_blocking(move || write_pack_settings_impl(&dir, &settings)).await {
        Ok(value) => value.map_err(|e| e.to_string()),
        Err(e) => Err(format!("pack authoring task panicked: {e}")),
    }
}

/// Reads an image from an arbitrary disk path as a `data:` URL, for the
/// wizard's cover previews (the author's freshly picked source file, and the
/// cover already sitting in the pack folder).
///
/// Both live outside any app-owned directory, so Tauri's asset protocol can't
/// serve them without widening `assetProtocol.scope` to the whole filesystem —
/// a grant that would apply to every page in the webview, not just this wizard.
/// Reading them through a command instead keeps the scope narrow. Only the
/// extensions the wizard's own file picker offers are accepted, so this is not
/// a general-purpose file reader. `Ok(None)` means "no such file", which is the
/// normal answer for a pack with no cover yet.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_image_file(path: PathBuf) -> Result<Option<String>, String> {
    const ALLOWED: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !ALLOWED.contains(&extension.as_str()) {
        return Err(format!(
            "unsupported image type `{extension}` (expected one of {})",
            ALLOWED.join(", ")
        ));
    }
    crate::image_data_url::read_as_data_url(&path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- write_pack_manifest / read_pack_settings / write_pack_settings ------

    fn sample_manifest_input() -> PackManifestInput {
        PackManifestInput {
            name: "Test Pack".to_owned(),
            version: "1.0.0".to_owned(),
            author: "tester".to_owned(),
            tts_engine: "ElevenLabs".to_owned(),
            tts_voice: None,
            locale: Some("pl-PL".to_owned()),
            description: None,
            requirements: vec![],
        }
    }

    #[tokio::test]
    async fn write_pack_manifest_writes_a_readable_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let summary = write_pack_manifest(dir.path().to_path_buf(), sample_manifest_input())
            .await
            .expect("valid manifest input is accepted");
        assert_eq!(summary.name, "Test Pack");
        assert!(dir.path().join("manifest.json").is_file());
    }

    #[tokio::test]
    async fn write_pack_manifest_reports_invalid_input_as_a_string_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut input = sample_manifest_input();
        input.name = String::new();
        let err = write_pack_manifest(dir.path().to_path_buf(), input)
            .await
            .unwrap_err();
        assert!(!err.is_empty());
    }

    #[tokio::test]
    async fn read_pack_settings_on_a_folder_with_no_settings_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let settings = read_pack_settings(dir.path().to_path_buf()).await.unwrap();
        assert!(settings.is_none());
    }

    #[tokio::test]
    async fn write_then_read_pack_settings_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let settings = VoicePackSettings {
            sound: Some(gr_core::PackSoundOverrides {
                playback_speed: Some(1.2),
                max_catch_up_speed: None,
            }),
            ocr: None,
            hook: None,
        };
        write_pack_settings(dir.path().to_path_buf(), settings.clone())
            .await
            .expect("valid settings are written");
        let read_back = read_pack_settings(dir.path().to_path_buf())
            .await
            .unwrap()
            .expect("settings.json now exists");
        assert_eq!(read_back, settings);
    }

    // -- read_image_file -------------------------------------------------------

    #[tokio::test]
    async fn read_image_file_rejects_an_unsupported_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover.gif");
        std::fs::write(&path, b"not really a gif").unwrap();
        let err = read_image_file(path).await.unwrap_err();
        assert!(err.contains("gif"));
    }

    #[tokio::test]
    async fn read_image_file_accepts_every_allowed_extension_case_insensitively() {
        // `read_image_file` only gates on the extension and then hands the
        // raw bytes to `image_data_url::read_as_data_url`, which base64s the
        // file as-is without decoding it — so a fixture only needs to exist,
        // not be a real image, to exercise every accepted extension.
        let dir = tempfile::tempdir().unwrap();
        for ext in ["jpg", "JPEG", "png", "WebP"] {
            let path = dir.path().join(format!("cover.{ext}"));
            std::fs::write(&path, b"fixture bytes").unwrap();
            let result = read_image_file(path).await.unwrap();
            assert!(result.is_some(), "extension `{ext}` should be accepted");
        }
    }

    #[tokio::test]
    async fn read_image_file_missing_file_is_ok_none_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("cover.png");
        let result = read_image_file(missing).await.unwrap();
        assert!(result.is_none());
    }

    // -- set_pack_cover ---------------------------------------------------------

    #[tokio::test]
    async fn set_pack_cover_with_no_source_clears_the_cover() {
        let dir = tempfile::tempdir().unwrap();
        let result = set_pack_cover(dir.path().to_path_buf(), None, CoverFormat::Jpeg, None)
            .await
            .expect("clearing with no existing cover is a no-op, not an error");
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn set_pack_cover_imports_and_scales_a_source_image() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.png");
        let img = image::RgbaImage::from_pixel(920, 430, image::Rgba([10, 20, 30, 255]));
        img.save(&source).unwrap();

        let result = set_pack_cover(
            dir.path().to_path_buf(),
            Some(source),
            CoverFormat::Jpeg,
            None,
        )
        .await
        .expect("valid source image imports successfully");
        assert!(result.is_some());
        assert!(dir.path().join("images/cover.jpg").is_file());
    }
}

/// Imports (or removes) the pack's cover image.
///
/// When `source_path` is provided, the file is decoded, scaled and
/// centre-cropped to 460×215, and written as `<dir>/images/cover.jpg`.
/// Any previous cover candidates (`cover.jpg`, `.jpeg`, `.png`, `.webp`)
/// are removed first. When `source_path` is `None`, all cover candidates
/// are removed and the pack has no cover.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn set_pack_cover(
    dir: PathBuf,
    source_path: Option<PathBuf>,
    format: CoverFormat,
    crop: Option<CoverCrop>,
) -> Result<Option<String>, String> {
    match tokio::task::spawn_blocking(move || {
        set_pack_cover_impl(&dir, source_path.as_deref(), format, crop)
    })
    .await
    {
        Ok(value) => value.map_err(|e| e.to_string()),
        Err(e) => Err(format!("set pack cover task panicked: {e}")),
    }
}
