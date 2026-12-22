//! Public API + entry point for the pack builder.
//!
//! Module map for the `pack_builder` concern. The implementation lives in
//! sibling files (`types`, `hash`, `streams`, `walk`, `manifest`,
//! `pipeline`) so each one stays under ~150 lines. Tests live in `tests`
//! (separate file to keep this one a pure module map).
//!
//! See [`build_pack_from_dir`] for the high-level doc; compression policy
//! and zip-layout details are documented there.

mod hash;
mod manifest;
mod pipeline;
mod streams;
mod types;
mod walk;

#[cfg(test)]
mod tests;

pub use types::{PackBuildError, PackBuildOutput, ProgressCallback};

use std::fs::{self, File};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use gr_core::{AUDIO_DIR, IMAGES_DIR, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY, SUBTITLES_ENTRY};

use pipeline::{
    write_audio, write_images, write_manifest, write_plugin, write_preset, write_settings,
    write_subtitles, ProgressState,
};
use streams::Copier;
use types::io_err;
use walk::{list_files_sorted, total_bytes};

/// Build a self-containing pack from an unpacked folder. Blocking — call on
/// the Tauri `spawn_blocking` pool.
///
/// The builder consumes a folder that has already passed
/// [`crate::pack_validate::validate_pack_dir`]. It walks the **allowlisted
/// pack layout** (see `pack_validate`) and emits a self-containing zip
/// whose central directory carries the resolved `manifest.json`,
/// `subtitles.json`, `audio/*.opus`, optional `preset.json`, optional
/// `settings.json`, optional `plugin.dll`, and the `images/` folder. Anything else in the folder
/// (stray files, dotfiles, unknown subfolders, wrong-type files) is
/// **skipped and never written into the zip**, mirroring the report from
/// the validation step.
///
/// Every included file is streamed via `io::copy`. The blake3 checksum and
/// total byte count come from a single sequential read of the produced
/// zip — ZipWriter rewrites local headers in place after compression,
/// which makes a hash-on-write approach infeasible without buffering the
/// whole archive.
///
/// Compression policy:
/// * `manifest.json`, `subtitles.json`, `preset.json`, `settings.json` →
///   `Deflated` (small + high redundancy).
/// * `audio/*.opus`, `plugin.dll`, `images/*` → `Stored` (already compressed
///   or incompressible; deflate would only waste CPU).
pub fn build_pack_from_dir(
    dir: &Path,
    out_path: &Path,
    progress: &ProgressCallback<'_>,
) -> Result<PackBuildOutput, PackBuildError> {
    check_layout(dir)?;

    let has_preset = dir.join(PRESET_ENTRY).is_file();
    let has_plugin = dir.join(PLUGIN_ENTRY).is_file();
    let has_settings = dir.join(SETTINGS_ENTRY).is_file();
    let subtitles_path = dir.join(SUBTITLES_ENTRY);
    let settings_path = dir.join(SETTINGS_ENTRY);
    let manifest_bytes = manifest::resolve_manifest_bytes(dir, has_preset, has_plugin)?;
    validate_before_build(dir)?;

    // `audio/` and `images/` are enumerated exactly once here; the listings
    // carry each file's size and mtime and are handed straight to the
    // `write_*` calls below. Re-reading the directory for the byte total,
    // again for the file count, and a third time to write it used to cost
    // three `read_dir` passes plus five `metadata()` syscalls per clip — on
    // a 150k-clip pack that is 750k syscalls, every one of them a target
    // Windows Defender can choose to inspect.
    let audio_files = list_files_sorted(&dir.join(AUDIO_DIR));
    let mut image_files = list_files_sorted(&dir.join(IMAGES_DIR));

    let total_bytes = manifest_bytes.len() as u64
        + total_bytes(&audio_files)
        + total_bytes(&image_files)
        + walk::file_size(&dir.join(PRESET_ENTRY)).unwrap_or(0)
        + walk::file_size(&settings_path).unwrap_or(0)
        + walk::file_size(&dir.join(PLUGIN_ENTRY)).unwrap_or(0)
        + walk::file_size(&subtitles_path).unwrap_or(0);

    // File-count total: manifest + subtitles + every audio clip + optional
    // preset/settings/plugin + every image. Known up front so the wizard can render
    // "0 / N files" immediately, before the first byte is written.
    let total_files = 1
        + 1
        + audio_files.len() as u32
        + u32::from(has_preset)
        + u32::from(has_settings)
        + u32::from(has_plugin)
        + image_files.len() as u32;

    ensure_parent_dir(out_path)?;
    let file = File::create(out_path).map_err(|e| io_err(out_path, e))?;
    let mut writer = ZipWriter::new(file);

    let opts_text = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let opts_raw = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    let mut state = ProgressState {
        bytes_done: 0,
        bytes_total: total_bytes,
        files_done: 0,
        files_total: total_files,
        progress,
        copier: Copier::new(),
    };
    progress(0, Some(total_bytes), 0, total_files);

    write_manifest(&mut writer, dir, &manifest_bytes, opts_text, &mut state)?;
    write_subtitles(&mut writer, &subtitles_path, opts_text, &mut state)?;
    write_audio(&mut writer, &audio_files, opts_raw, &mut state)?;
    write_preset(&mut writer, dir, opts_text, &mut state)?;
    write_settings(&mut writer, dir, opts_text, &mut state)?;
    write_plugin(&mut writer, dir, opts_raw, &mut state)?;
    write_images(&mut writer, &mut image_files, opts_raw, &mut state)?;

    writer
        .finish()
        .map_err(|e| PackBuildError::Zip(e.to_string()))?;

    // After `finish` we have the authoritative size; emit a final 100% tick
    // for both byte and file counts (ZipWriter's in-place header rewrites
    // make honest byte-by-byte progress during `finish` itself infeasible).
    progress(total_bytes, Some(total_bytes), total_files, total_files);

    let (checksum, file_size_bytes) = hash::hash_output_zip(out_path)?;
    progress(
        file_size_bytes,
        Some(file_size_bytes),
        total_files,
        total_files,
    );

    Ok(PackBuildOutput {
        checksum,
        file_size_bytes,
    })
}

/// Validates the high-level folder shape before any zip writing happens.
/// The wizard's validator already surfaces per-file errors; this is just a
/// cheap upfront guard so we never open a zip handle against a bad layout.
fn check_layout(dir: &Path) -> Result<(), PackBuildError> {
    if !dir.is_dir() {
        return Err(PackBuildError::InvalidLayout(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    let has_preset = dir.join(PRESET_ENTRY).is_file();
    let has_plugin = dir.join(PLUGIN_ENTRY).is_file();
    if !has_preset && !has_plugin {
        return Err(PackBuildError::MissingCapability);
    }
    if !dir.join(SUBTITLES_ENTRY).is_file() {
        return Err(PackBuildError::InvalidLayout(format!(
            "missing required {SUBTITLES_ENTRY}"
        )));
    }
    Ok(())
}

/// Ensures the parent directory of `out_path` exists so `File::create`
/// cannot fail with `NotFound` on a fresh output destination.
fn ensure_parent_dir(out_path: &Path) -> Result<(), PackBuildError> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        }
    }
    Ok(())
}

fn validate_before_build(dir: &Path) -> Result<(), PackBuildError> {
    // Structural depth: re-assert the folder shape (layout, manifest,
    // subtitles, capability, extensions) without opening a single audio clip.
    // The wizard's deep pass already decoded every clip end-to-end moments
    // ago; re-sniffing each `.opus` header here would only duplicate that work
    // and re-burst Windows Defender across the whole pack.
    let report = crate::pack_validate::validate_pack_dir_structural(dir);
    if report.errors.is_empty() {
        return Ok(());
    }
    let details = report
        .errors
        .iter()
        .map(|issue| match &issue.path {
            Some(path) => format!("{path}: {}", issue.message),
            None => issue.message.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ");
    Err(PackBuildError::InvalidLayout(details))
}
