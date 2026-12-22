//! Per-entry zip-writing helpers. Each `write_*` function streams one
//! section of the allowlisted pack layout into the open zip. The main
//! [`super::build_pack_from_dir`] orchestrator calls them in order, with
//! a progress tick between sections.
//!
//! Kept separate from the main entry point so each per-section write is a
//! small, testable unit (and so the orchestration function itself stays
//! under ~100 lines).

use std::fs::File;
use std::path::Path;

use gr_core::{
    AUDIO_DIR, IMAGES_DIR, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY,
    SUBTITLES_ENTRY,
};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use super::streams::{with_mtime, with_source_mtime, Copier};
use super::types::{PackBuildError, ProgressCallback};
use super::walk::PackFile;

/// Running progress state threaded through every `write_*` call. `bytes`
/// tracks uncompressed source bytes written so far; `files` tracks pack
/// entries written so far. Both totals are known up front (computed in
/// `build_pack_from_dir` before any zip writing starts).
///
/// Also owns the [`Copier`] every entry streams through, so the whole build
/// shares one staging buffer — see [`Copier`] for why that matters at
/// 150k entries.
pub(super) struct ProgressState<'a> {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u32,
    pub files_total: u32,
    pub progress: &'a ProgressCallback<'a>,
    pub copier: Copier,
}

impl ProgressState<'_> {
    fn tick(&mut self, bytes_written: u64) {
        self.bytes_done += bytes_written;
        self.files_done += 1;
        (self.progress)(
            self.bytes_done,
            Some(self.bytes_total),
            self.files_done,
            self.files_total,
        );
    }
}

/// Write the resolved `manifest.json` (wizard-authored bytes already
/// serialised by `manifest::resolve_manifest_bytes`) to `dir/manifest.json`
/// first, then stream it into the zip like every other entry. Writing it
/// to disk (rather than only into the zip's in-memory buffer) means the
/// resolved manifest is inspectable in the pack folder after a build, and
/// its zip entry picks up a real mtime instead of the zip crate's fallback
/// date.
pub(super) fn write_manifest(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    manifest_bytes: &[u8],
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    let path = dir.join(MANIFEST_ENTRY);
    std::fs::write(&path, manifest_bytes).map_err(|e| super::types::io_err(&path, e))?;
    write_single_file(writer, &path, MANIFEST_ENTRY, opts, state)
}

/// Write `subtitles.json` from disk into the zip.
pub(super) fn write_subtitles(
    writer: &mut ZipWriter<File>,
    subtitles_path: &Path,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    write_single_file(writer, subtitles_path, SUBTITLES_ENTRY, opts, state)
}

/// Write every `audio/*.opus` (already validated) into the zip. Defends in
/// depth against a stray non-`.opus` file sneaking through. `files` is the
/// listing `build_pack_from_dir` already enumerated for the byte/file
/// totals — the folder is never read a second time.
pub(super) fn write_audio(
    writer: &mut ZipWriter<File>,
    files: &[PackFile],
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    for file in files {
        if file.path.extension().and_then(|e| e.to_str()) != Some("opus") {
            continue;
        }
        write_dir_file(writer, file, AUDIO_DIR, opts, state)?;
    }
    Ok(())
}

/// Write `preset.json` if present. No-op otherwise.
pub(super) fn write_preset(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    write_optional_single_file(writer, &dir.join(PRESET_ENTRY), PRESET_ENTRY, opts, state)
}

pub(super) fn write_settings(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    write_optional_single_file(
        writer,
        &dir.join(SETTINGS_ENTRY),
        SETTINGS_ENTRY,
        opts,
        state,
    )
}

/// Write `plugin.dll` if present. No-op otherwise.
pub(super) fn write_plugin(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    write_optional_single_file(writer, &dir.join(PLUGIN_ENTRY), PLUGIN_ENTRY, opts, state)
}

/// Write every `images/*` (already validated by extension + header).
/// `cover.*` is written first so the cover lives at a stable offset.
pub(super) fn write_images(
    writer: &mut ZipWriter<File>,
    files: &mut [PackFile],
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    files.sort_by_key(|f| {
        let name = f
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.starts_with("cover.") {
            (0, name)
        } else {
            (1, name)
        }
    });
    for file in files.iter() {
        write_dir_file(writer, file, IMAGES_DIR, opts, state)?;
    }
    Ok(())
}

/// Streams one enumerated directory entry into `<archive_dir>/<name>`,
/// reusing the size and mtime `read_dir` already handed us.
fn write_dir_file(
    writer: &mut ZipWriter<File>,
    file: &PackFile,
    archive_dir: &str,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    let Some(name) = file.path.file_name().and_then(|n| n.to_str()) else {
        return Ok(());
    };
    let archive_name = format!("{archive_dir}/{name}");
    let written = state.copier.stream_file_into_zip(
        writer,
        &file.path,
        &archive_name,
        with_mtime(opts, file.modified),
        &file.path,
    )?;
    state.tick(written);
    Ok(())
}

/// Streams one of the pack's single-file entries. Unlike the directory
/// entries these are not enumerated up front, so they read their own mtime.
fn write_single_file(
    writer: &mut ZipWriter<File>,
    path: &Path,
    archive_name: &str,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    let written = state.copier.stream_file_into_zip(
        writer,
        path,
        archive_name,
        with_source_mtime(opts, path),
        path,
    )?;
    state.tick(written);
    Ok(())
}

/// [`write_single_file`] for the entries that may legitimately be absent.
fn write_optional_single_file(
    writer: &mut ZipWriter<File>,
    path: &Path,
    archive_name: &str,
    opts: SimpleFileOptions,
    state: &mut ProgressState<'_>,
) -> Result<(), PackBuildError> {
    if !path.is_file() {
        return Ok(());
    }
    write_single_file(writer, path, archive_name, opts, state)
}
