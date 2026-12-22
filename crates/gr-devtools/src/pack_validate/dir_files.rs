//! Per-entry checks for the two **directory-walking** entries of the pack
//! layout: `audio/` (`.opus` clips with header sniff + in-process libopus
//! full decode via `gr-opus` when requested) and `images/` (jpeg/png/webp
//! cover + extras with header sniff). Single-file entries live in
//! `single_files.rs`.
//!
//! Optimisations (anti-Defender):
//! * `DirEntry::file_type()` skips the per-entry `Path::is_file()` stat
//!   syscall — every entry was already validated by `read_dir`.
//! * Extension pre-filter runs **before** the parallel `par_iter` pass, so
//!   files with the wrong extension never trigger an `open()` (and
//!   therefore never trigger Windows Defender's real-time scanner).
//! * `sniff_audio` / `sniff_image` keep their own extension short-circuit
//!   as defence in depth — the pre-filter is a perf win, not a
//!   correctness boundary.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use gr_core::{AUDIO_DIR, COVER_CANDIDATES, IMAGES_DIR};
use rayon::prelude::*;
use tracing::{info, warn};

use super::cache::{fingerprint, Cache, CacheEntry, CachedDeepCheck};
use super::deep_audio::{decode_validate_with_checksum, DecodeCounters};
use super::sniff::{sniff_audio, sniff_image, AudioCheck, ImageCheck};
use super::types::{AudioDepth, PackIssue, ValidationProgressCallback};

/// Progress tick granularity — the deep audio walker emits one `info!` per
/// this many OK clips. 100 keeps a 150k-clip pack down to ~1500 progress
/// lines instead of the 150k per-clip debug entries that used to flood the
/// JSON log.
const DEEP_PROGRESS_EVERY_OK: u64 = 100;

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_audio(
    dir: &Path,
    depth: AudioDepth,
    cache: Option<&Cache>,
    cache_out: &mut Vec<CacheEntry>,
    errors: &mut Vec<PackIssue>,
    warnings: &mut Vec<PackIssue>,
    audio_ids: &mut Vec<String>,
    done: &AtomicU32,
    total: u32,
    progress: &ValidationProgressCallback<'_>,
    counters: Arc<DecodeCounters>,
) {
    let audio_dir = dir.join(AUDIO_DIR);
    if !audio_dir.is_dir() {
        return;
    }
    let (paths, non_opus): (Vec<PathBuf>, Vec<PathBuf>) = match fs::read_dir(&audio_dir) {
        Ok(entries) => {
            let mut opus = Vec::new();
            let mut other = Vec::new();
            for entry in entries.flatten() {
                // `file_type()` uses GetFileAttributesExW on Windows —
                // no metadata syscall, no file open, no Defender scan.
                let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
                if !is_file {
                    continue;
                }
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                if ext.as_deref() == Some(super::types::AUDIO_EXT) {
                    opus.push(path);
                } else {
                    other.push(path);
                }
            }
            opus.sort();
            other.sort();
            (opus, other)
        }
        Err(e) => {
            errors.push(PackIssue::new(
                Some(format!("{AUDIO_DIR}/")),
                format!("nie udało się odczytać katalogu: {e}"),
            ));
            return;
        }
    };

    // Non-opus files in audio/ are an error per the allowlist, but we do
    // **not** open them — extension alone is enough. The user's wish is
    // for validation to stay cheap on Windows where Defender scans every
    // open.
    for path in &non_opus {
        let rel = format!(
            "{AUDIO_DIR}/{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("")
        );
        let found_ext = path.extension().and_then(|e| e.to_str()).unwrap_or("?");
        errors.push(PackIssue::new(
            Some(rel.clone()),
            format!("rozszerzenie musi być .opus (znaleziono {found_ext})"),
        ));
        warnings.push(PackIssue::new(
            Some(rel),
            "zostanie pominięty przy budowaniu",
        ));
    }
    if !non_opus.is_empty() {
        let d = done.fetch_add(non_opus.len() as u32, Ordering::Relaxed) + non_opus.len() as u32;
        progress(d, total);
    }

    if paths.is_empty() {
        return;
    }

    // Structural pass (build-time guard): the wizard already deep-validated
    // every clip moments ago, so re-opening each file here would only
    // duplicate that decode work — and re-burst Windows Defender's real-time
    // scanner. Accept every correctly-named `.opus` by the extension split
    // already computed above; open nothing.
    if depth == AudioDepth::Structural {
        for path in &paths {
            push_stem(path, audio_ids);
        }
        let n = paths.len() as u32;
        let d = done.fetch_add(n, Ordering::Relaxed) + n;
        progress(d, total);
        return;
    }

    // Header-only pass (cheap unit tests, public shallow API) — sniff the
    // 16-byte magic, skip the full decode.
    if depth == AudioDepth::Header {
        let checks: Vec<_> = paths
            .par_iter()
            .map(|path| {
                let check = sniff_audio(path);
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress(d, total);
                (path.clone(), check)
            })
            .collect();
        for (path, check) in checks {
            let rel = audio_rel(&path);
            match check {
                AudioCheck::Ok => push_stem(&path, audio_ids),
                AudioCheck::WrongExtension => unreachable!("pre-filtered"),
                AudioCheck::BadHeader => skip_clip(
                    errors,
                    warnings,
                    rel,
                    "nagłówek pliku nie zgadza się z Ogg".to_owned(),
                ),
                AudioCheck::IoError(e) => skip_clip(
                    errors,
                    warnings,
                    rel,
                    format!("nie udało się odczytać nagłówka: {e}"),
                ),
            }
        }
        return;
    }

    // Deep path — a single full in-process libopus decode (via `gr-opus`)
    // per clip. The demuxer re-checks the Ogg container header, so there is
    // no separate sniff open: each clip is opened exactly once and read
    // front-to-back. Runs on the global Rayon pool; the decode is in-process
    // so there is no per-clip child process spawn rate that needs
    // Defender-pacing.
    //
    // When a cache is supplied, clips whose metadata fingerprint matches a
    // cached entry are reported from the cache **without opening the file**
    // — the dominant cost on a 150k-clip pack. Cached transient I/O
    // failures are not stored, so every cache miss falls through to a fresh
    // decode; the cache is rewritten only with stable, content-derived
    // outcomes.
    let checks: Vec<_> = paths
        .par_iter()
        .map(|path| {
            let rel = audio_rel(path);
            let fp = fingerprint(path);
            let result = match cache.and_then(|c| c.lookup(&rel, fp)) {
                Some(entry) => DeepPassResult::Cached {
                    fp,
                    entry: entry.clone(),
                },
                None => {
                    let (check, checksum) = decode_validate_with_checksum(path);
                    match checksum {
                        Some(checksum) => match CachedDeepCheck::from_deep(check, checksum) {
                            Some(cached) => DeepPassResult::Decoded { fp, cached },
                            None => DeepPassResult::IoTransient,
                        },
                        None => DeepPassResult::IoTransient,
                    }
                }
            };
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            progress(d, total);
            (rel, result)
        })
        .collect();
    let processed = checks.len() as u64;
    for (rel, result) in checks {
        apply_deep_result(
            &rel, result, errors, warnings, audio_ids, cache_out, &counters,
        );
    }
    debug_assert!(processed <= u32::MAX as u64, "u32 progress counter wraps");
    let _ = processed;
}

/// Per-clip outcome for the deep pass. Distinguishes cache hits, fresh
/// decodes, and transient I/O failures (the only failure mode the cache
/// intentionally refuses to record).
enum DeepPassResult {
    Cached {
        fp: Option<super::cache::FileFingerprint>,
        entry: super::cache::CacheEntry,
    },
    Decoded {
        fp: Option<super::cache::FileFingerprint>,
        cached: CachedDeepCheck,
    },
    IoTransient,
}

fn apply_deep_result(
    rel: &str,
    result: DeepPassResult,
    errors: &mut Vec<PackIssue>,
    warnings: &mut Vec<PackIssue>,
    audio_ids: &mut Vec<String>,
    cache_out: &mut Vec<CacheEntry>,
    counters: &DecodeCounters,
) {
    match result {
        DeepPassResult::Cached { fp, entry } => {
            if entry.is_valid {
                push_audio_id_from_rel(rel, audio_ids);
                note_decode_ok(counters, rel);
            } else {
                let outcome = if entry.is_valid {
                    super::cache::CachedOutcome::Ok
                } else {
                    super::cache::CachedOutcome::Corrupt(
                        entry
                            .message
                            .clone()
                            .unwrap_or_else(|| "plik audio jest uszkodzony".to_owned()),
                    )
                };
                let msg = entry
                    .message
                    .clone()
                    .unwrap_or_else(|| "plik audio jest uszkodzony".to_owned());
                warn!(
                    target: "gr_devtools::pack_validate::deep_audio",
                    clip = %rel,
                    reason = %msg,
                    "deep audio: clip failed cached check"
                );
                bump_decode_counter(counters, &outcome);
                skip_clip(errors, warnings, rel.to_owned(), msg);
            }
            if let Some(fp) = fp {
                cache_out.push(CacheEntry {
                    path: rel.to_owned(),
                    size_bytes: fp.size_bytes,
                    modified_unix_ms: fp.modified_unix_ms,
                    checksum: entry.checksum,
                    is_valid: entry.is_valid,
                    message: entry.message,
                });
            }
        }
        DeepPassResult::Decoded { fp, cached } => {
            let CachedDeepCheck { outcome, checksum } = cached;
            let is_valid = matches!(outcome, super::cache::CachedOutcome::Ok);
            if is_valid {
                push_audio_id_from_rel(rel, audio_ids);
                note_decode_ok(counters, rel);
            } else if let Some(msg) = deep_outcome_message(&outcome) {
                warn!(
                    target: "gr_devtools::pack_validate::deep_audio",
                    clip = %rel,
                    reason = %msg,
                    "deep audio: clip decode failed"
                );
                bump_decode_counter(counters, &outcome);
                skip_clip(errors, warnings, rel.to_owned(), msg);
            } else {
                bump_decode_counter(counters, &outcome);
            }
            if let Some(fp) = fp {
                cache_out.push(CacheEntry {
                    path: rel.to_owned(),
                    size_bytes: fp.size_bytes,
                    modified_unix_ms: fp.modified_unix_ms,
                    checksum,
                    is_valid,
                    message: deep_outcome_message(&outcome),
                });
            }
        }
        DeepPassResult::IoTransient => {
            counters.io_error.fetch_add(1, Ordering::Relaxed);
            let msg = "nie udało się odczytać pliku: transientny błąd I/O (nie zapisano w cache)"
                .to_owned();
            warn!(
                target: "gr_devtools::pack_validate::deep_audio",
                clip = %rel,
                reason = %msg,
                "deep audio: transient I/O error"
            );
            errors.push(PackIssue::new(Some(rel.to_owned()), msg));
        }
    }
}

/// Increments the matching `DecodeCounters` field for the given cached
/// outcome. `Ok` is intentional — useful for the per-clip total — and the
/// periodic progress is emitted by [`note_decode_ok`], not here.
fn bump_decode_counter(counters: &DecodeCounters, outcome: &super::cache::CachedOutcome) {
    match outcome {
        super::cache::CachedOutcome::Ok => {
            counters.ok.fetch_add(1, Ordering::Relaxed);
        }
        super::cache::CachedOutcome::BadHeader => {
            counters.bad_header.fetch_add(1, Ordering::Relaxed);
        }
        super::cache::CachedOutcome::Corrupt(_) => {
            counters.corrupt.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn note_decode_ok(counters: &DecodeCounters, rel: &str) {
    let ok = counters.ok.fetch_add(1, Ordering::Relaxed) + 1;
    if ok.is_multiple_of(DEEP_PROGRESS_EVERY_OK) {
        info!(
            target: "gr_devtools::pack_validate::deep_audio",
            ok,
            last_clip = %truncate_for_log(rel, 60),
            "deep audio progress"
        );
    }
}

fn truncate_for_log(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        let mut t = s[..max].to_owned();
        t.push('…');
        t
    }
}

fn push_audio_id_from_rel(rel: &str, audio_ids: &mut Vec<String>) {
    if let Some(stem) = Path::new(rel).file_stem().and_then(|s| s.to_str()) {
        audio_ids.push(stem.to_owned());
    }
}

fn deep_outcome_message(outcome: &super::cache::CachedOutcome) -> Option<String> {
    match outcome {
        super::cache::CachedOutcome::Ok => None,
        super::cache::CachedOutcome::BadHeader => {
            Some("nagłówek pliku nie zgadza się z Ogg".to_owned())
        }
        super::cache::CachedOutcome::Corrupt(reason) => Some(format!(
            "plik audio jest uszkodzony — nie udało się zdekodować: {reason}"
        )),
    }
}

fn audio_rel(path: &Path) -> String {
    format!(
        "{AUDIO_DIR}/{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("")
    )
}

fn push_stem(path: &Path, audio_ids: &mut Vec<String>) {
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        audio_ids.push(stem.to_owned());
    }
}

/// Records a clip as a blocking error plus the "skipped at build" warning.
fn skip_clip(errors: &mut Vec<PackIssue>, warnings: &mut Vec<PackIssue>, rel: String, msg: String) {
    errors.push(PackIssue::new(Some(rel.clone()), msg));
    warnings.push(PackIssue::new(
        Some(rel),
        "zostanie pominięty przy budowaniu",
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_images(
    dir: &Path,
    errors: &mut Vec<PackIssue>,
    warnings: &mut Vec<PackIssue>,
    cover: &mut Option<String>,
    extra_image_count: &mut u32,
    done: &AtomicU32,
    total: u32,
    progress: &ValidationProgressCallback<'_>,
) {
    let images_dir = dir.join(IMAGES_DIR);
    if !images_dir.is_dir() {
        return;
    }
    let (paths, non_image): (Vec<PathBuf>, Vec<PathBuf>) = match fs::read_dir(&images_dir) {
        Ok(entries) => {
            let mut img = Vec::new();
            let mut other = Vec::new();
            for entry in entries.flatten() {
                let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
                if !is_file {
                    continue;
                }
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                if let Some(ext) = ext {
                    if super::types::IMAGE_EXTS.iter().any(|e| **e == ext) {
                        img.push(path);
                        continue;
                    }
                }
                other.push(path);
            }
            img.sort();
            other.sort();
            (img, other)
        }
        Err(e) => {
            errors.push(PackIssue::new(
                Some(format!("{IMAGES_DIR}/")),
                format!("nie udało się odczytać katalogu: {e}"),
            ));
            return;
        }
    };

    for path in &non_image {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_default();
        let rel = format!("{IMAGES_DIR}/{name}");
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext {
            Some(ext) if super::types::IMAGE_EXTS.iter().any(|e| **e == ext) => {
                unreachable!("pre-filtered")
            }
            Some(ext) => warnings.push(PackIssue::new(
                Some(rel),
                format!("rozszerzenie .{ext} nie jest wspierane; zostanie pominięty"),
            )),
            None => warnings.push(PackIssue::new(
                Some(rel),
                "zostanie pominięty (brak rozszerzenia)".to_owned(),
            )),
        }
    }
    if !non_image.is_empty() {
        let d = done.fetch_add(non_image.len() as u32, Ordering::Relaxed) + non_image.len() as u32;
        progress(d, total);
    }

    if paths.is_empty() {
        return;
    }

    let outcomes: Vec<_> = paths
        .par_iter()
        .map(|path| {
            let outcome = sniff_image(path);
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            progress(d, total);
            (path.clone(), outcome)
        })
        .collect();

    for (path, outcome) in outcomes {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_default();
        let rel = format!("{IMAGES_DIR}/{name}");
        match outcome {
            ImageCheck::Ok => {}
            ImageCheck::BadHeader => errors.push(PackIssue::new(
                Some(rel.clone()),
                "nagłówek pliku nie zgadza się z deklarowanym typem obrazu".to_owned(),
            )),
            ImageCheck::IoError(e) => errors.push(PackIssue::new(
                Some(rel.clone()),
                format!("nie udało się odczytać nagłówka: {e}"),
            )),
        }
        *extra_image_count += 1;
        let candidate = format!("{IMAGES_DIR}/{}", name.to_ascii_lowercase());
        let candidate_rank = COVER_CANDIDATES
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(&candidate));
        let current_rank = cover.as_ref().and_then(|current| {
            COVER_CANDIDATES
                .iter()
                .position(|entry| entry.eq_ignore_ascii_case(current))
        });
        if candidate_rank.is_some() && (current_rank.is_none() || candidate_rank < current_rank) {
            if cover.is_none() {
                *extra_image_count -= 1;
            }
            *cover = Some(name);
        }
    }
}
