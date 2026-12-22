//! Public API + entry point for the pack validator.
//!
//! Module map for the `pack_validate` concern. The implementation lives in
//! sibling files (`types`, `sniff`, `single_files`, `dir_files`, `cross`,
//! `deep_audio`) so each one stays under ~150 lines. Tests live in `tests`
//! (separate file to keep this one a pure module map).
//!
//! See [`validate_pack_dir`] for the high-level doc; the allowlist policy
//! is documented there and re-stated in [`is_allowlisted_root`].

mod cache;
mod cross;
mod deep_audio;
mod dir_files;
mod single_files;
mod sniff;
mod summary;
mod types;

#[cfg(test)]
mod summary_tests;
#[cfg(test)]
mod tests;

pub use summary::summarize_pack_dir;
pub use types::{
    ManifestSummary, PackFolderSummary, PackIssue, PackValidationReport, ValidationProgressCallback,
};

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicU32;
use std::sync::Arc;
use std::time::Instant;

use gr_core::{
    AUDIO_DIR, IMAGES_DIR, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY,
    SUBTITLES_ENTRY,
};
use tracing::info;

use cache::{Cache, CacheEntry};
use cross::{audio_ids_as_set, cross_check_subtitles_vs_audio, sweep_top_level_allowlist};
use deep_audio::DecodeCounters;
use dir_files::{validate_audio, validate_images};
use single_files::{
    validate_manifest, validate_plugin, validate_preset, validate_settings, validate_subtitles,
};
use types::AudioDepth;

/// Top-level folder names (and the five root files) that are part of a
/// voice pack. Anything else is **skipped** by the builder; the validator
/// surfaces each offender as a warning so the user knows what will be
/// excluded before they click "Build".
///
/// Kept `pub(crate)` so the test module can assert against it.
pub(crate) fn is_allowlisted_root(name: &str) -> bool {
    matches!(
        name,
        MANIFEST_ENTRY
            | SETTINGS_ENTRY
            | SUBTITLES_ENTRY
            | PRESET_ENTRY
            | PLUGIN_ENTRY
            | AUDIO_DIR
            | IMAGES_DIR
    ) || name.starts_with('.')
}

/// Upper bound on how many issues of each kind (`errors` / `warnings`) the
/// report carries back across the Tauri boundary. A fully-corrupt pack with
/// 150k clips would otherwise produce 150k of each; the frontend only needs
/// enough to show the dev what's wrong, and the total is reported separately.
/// When the cap is hit, a synthetic trailing issue records how many were
/// elided.
const MAX_ISSUES: usize = 500;

/// Run the full validation pass over `dir` with header-only audio checks.
/// Blocking; the Tauri layer wraps the call in `spawn_blocking`. Reports no
/// progress — see [`validate_pack_dir_with_progress`] for the wizard's
/// progress bar. The cheap path is reserved for the build-time layout
/// guard and unit tests with synthetic Ogg fixtures; the wizard always
/// requests the deep pass so full Ogg/Opus decoding actually runs.
pub fn validate_pack_dir(dir: &Path) -> PackValidationReport {
    validate_pack_dir_with_progress(dir, false, &|_, _| {})
}

/// Structural-only validation for the build-time guard. Identical to the
/// shallow pass in every check **except** audio: clips are accepted by
/// extension via `read_dir` alone, never opened. The wizard's deep pass ran
/// moments earlier and already decoded every clip end-to-end, so re-inspecting
/// clip *content* here would only duplicate that work — and re-trigger Windows
/// Defender on every clip open. Layout, manifest, subtitles, capability, and
/// extension rules are still enforced.
pub fn validate_pack_dir_structural(dir: &Path) -> PackValidationReport {
    validate_with_depth(dir, AudioDepth::Structural, &|_, _| {})
}

/// Truncates `issues` to [`MAX_ISSUES`], appending a summary entry naming how
/// many were dropped so the UI can say "+N more" instead of silently hiding
/// them.
fn cap_issues(issues: &mut Vec<PackIssue>) {
    if issues.len() > MAX_ISSUES {
        let dropped = issues.len() - MAX_ISSUES;
        issues.truncate(MAX_ISSUES);
        issues.push(PackIssue::new(
            None,
            format!("… oraz {dropped} więcej (lista skrócona)"),
        ));
    }
}

/// Counts the regular files directly under `dir` (non-recursive). Used
/// up-front to size the validation progress bar — cheap `read_dir` +
/// `file_type()` stats, no file opens.
fn count_dir_files(dir: &Path) -> u32 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .count() as u32
}

/// Same as [`validate_pack_dir`], but reports file-count progress
/// (`done`/`total`) as the audio and image header sniffs run — the two
/// passes that dominate wall-time on large packs. `total` is known before
/// any sniffing starts, so the wizard can render a percentage immediately.
///
/// The validator never mutates the folder. It only reads small header
/// slices of audio / image / DLL files, so multi-GB clip folders stay
/// cheap to validate (header check is parallelised with `rayon`).
///
/// When `deep` is `true`, every `audio/*.opus` clip is fully decoded
/// in-process (via `gr-opus`) after the header sniff — the wizard always
/// requests the deep pass; `false` disables it (header sniff only), which
/// is what the build-time layout guard and cheap unit tests want.
pub fn validate_pack_dir_with_progress(
    dir: &Path,
    deep: bool,
    progress: &ValidationProgressCallback<'_>,
) -> PackValidationReport {
    let depth = if deep {
        AudioDepth::Deep
    } else {
        AudioDepth::Header
    };
    validate_with_depth(dir, depth, progress)
}

/// Shared driver for all three audio depths (structural / header / deep). The
/// public entry points differ only in which [`AudioDepth`] they request.
fn validate_with_depth(
    dir: &Path,
    depth: AudioDepth,
    progress: &ValidationProgressCallback<'_>,
) -> PackValidationReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut manifest = None;
    let mut has_preset = false;
    let mut has_plugin = false;
    let mut has_settings = false;
    let mut subtitle_count: u32 = 0;
    let mut clip_count: u32 = 0;
    let mut cover: Option<String> = None;
    let mut extra_image_count: u32 = 0;

    if !dir.is_dir() {
        errors.push(PackIssue::new(
            None,
            format!("ścieżka nie jest katalogiem: {}", dir.display()),
        ));
        return PackValidationReport {
            manifest,
            has_preset,
            has_plugin,
            has_settings,
            subtitle_count,
            clip_count,
            cover,
            extra_image_count,
            errors,
            warnings,
        };
    }

    validate_manifest(dir, &mut manifest, &mut errors);
    let subtitles = validate_subtitles(dir, &mut errors);
    if let Some(s) = &subtitles {
        subtitle_count = s.entries.len() as u32;
    }

    let total_files =
        count_dir_files(&dir.join(AUDIO_DIR)) + count_dir_files(&dir.join(IMAGES_DIR));
    let done = AtomicU32::new(0);
    progress(0, total_files);

    // The deep audio cache only makes sense for the deep pass — the
    // header/structural passes are already cheap and do not write the
    // artifact.
    let cache = if depth == AudioDepth::Deep {
        Some(Cache::load(dir))
    } else {
        None
    };
    let mut cache_out: Vec<CacheEntry> = Vec::new();
    let mut audio_ids: Vec<String> = Vec::new();
    let counters = Arc::new(DecodeCounters::default());
    let audio_started = Instant::now();
    validate_audio(
        dir,
        depth,
        cache.as_ref(),
        &mut cache_out,
        &mut errors,
        &mut warnings,
        &mut audio_ids,
        &done,
        total_files,
        progress,
        counters.clone(),
    );
    if depth == AudioDepth::Deep {
        let (ok, bad_header, corrupt, io_error) = counters.snapshot();
        info!(
            target: "gr_devtools::pack_validate::deep_audio",
            ok,
            bad_header,
            corrupt,
            io_error,
            elapsed_ms = audio_started.elapsed().as_millis() as u64,
            "deep audio pass finished"
        );
    }
    if let (AudioDepth::Deep, Some(_)) = (depth, cache.as_ref()) {
        Cache::write(dir, cache_out);
    }
    if let Some(set) = audio_ids_as_set(&audio_ids) {
        clip_count = set.len() as u32;
    }

    validate_preset(dir, &mut errors, &mut has_preset);
    validate_settings(dir, &mut errors, &mut has_settings);
    validate_plugin(dir, &mut errors, &mut has_plugin);

    validate_images(
        dir,
        &mut errors,
        &mut warnings,
        &mut cover,
        &mut extra_image_count,
        &done,
        total_files,
        progress,
    );
    // Parallel walkers emit their per-file ticks from worker threads, so the
    // callback order can end below the total even though every file was
    // handled. Publish the terminal tick after all passes have joined so the
    // last progress a consumer sees is always (total, total).
    progress(total_files, total_files);
    cross_check_subtitles_vs_audio(&subtitles, &audio_ids, &mut warnings);
    sweep_top_level_allowlist(dir, &mut warnings);

    if !has_preset && !has_plugin {
        errors.push(PackIssue::new(
            None,
            "voicepack musi zawierać co najmniej preset.json albo plugin.dll".to_owned(),
        ));
    }

    // Bound the lists so a pack with a huge number of bad clips can't produce a
    // multi-megabyte report across the Tauri boundary.
    cap_issues(&mut errors);
    cap_issues(&mut warnings);

    PackValidationReport {
        manifest,
        has_preset,
        has_plugin,
        has_settings,
        subtitle_count,
        clip_count,
        cover,
        extra_image_count,
        errors,
        warnings,
    }
}
