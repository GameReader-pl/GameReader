//! `validate_pack_dir` and `build_pack` — the wizard dev tool's backend.
//!
//! Both commands wrap the blocking work in [`tokio::task::spawn_blocking`]
//! so the Tauri async runtime stays responsive while the disk / zip / blake3
//! passes run. `build_pack` additionally emits [`PackBuildProgress`] events
//! for the wizard's progress bar; see the `progress_emitter` pattern below.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gr_devtools::{
    build_pack_from_dir, summarize_pack_dir,
    validate_pack_dir_with_progress as validate_pack_dir_impl, PackBuildOutput, PackFolderSummary,
    PackValidationReport,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::pack_builder_events::{PackBuildProgress, PackValidationProgress};
use crate::pack_work::PackWork;

/// Result of [`build_pack`]. Mirrors the two `EntryMeta` fields the wizard
/// needs to render the `index.json` envelope (checksum + size), without
/// making the frontend run a separate hashing pass.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ArtifactHash {
    /// blake3 hex digest of the artifact, lowercase.
    pub checksum: String,
    /// Artifact size in bytes. Stored as `u64` for multi-GB packs but
    /// exported to JS as `u32` (clamped), mirroring
    /// `VoicePack::zip_size_bytes`.
    #[specta(type = u32)]
    #[serde(
        serialize_with = "serialize_artifact_size",
        deserialize_with = "deserialize_artifact_size"
    )]
    pub file_size_bytes: u64,
}

fn serialize_artifact_size<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let clamped = u32::try_from(*value).unwrap_or(u32::MAX);
    serializer.serialize_u32(clamped)
}

fn deserialize_artifact_size<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = u32::deserialize(deserializer)?;
    Ok(u64::from(value))
}

/// Cheap folder probe used by the wizard on folder pick: reads
/// `manifest.json` (if present) and stats `preset.json` / `plugin.dll`
/// without opening them. Does not scan audio or image headers — that's
/// [`validate_pack_dir`] on the Validation step.
///
/// Returns `Ok(None)` for `manifest` when the folder has no
/// `manifest.json`; the wizard will author one in that case.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_pack_summary(dir: PathBuf) -> Result<PackFolderSummary, String> {
    match tokio::task::spawn_blocking(move || summarize_pack_dir(&dir)).await {
        Ok(value) => Ok(value),
        Err(e) => Err(format!("pack summary task panicked: {e}")),
    }
}

/// Runs the full validation pass (manifest, subtitles, audio headers **plus a
/// full in-process symphonia decode of every clip**, preset, plugin PE,
/// images, allowlist sweep). Returns the aggregated report; the wizard
/// renders errors and warnings inline and gates "Next" on the report. Emits
/// [`PackValidationProgress`] (file counts, not bytes) while the audio deep
/// pass runs, so the wizard can show "N / M plików".
///
/// Deep decoding needs no external tool or configuration — `symphonia` is
/// statically linked into the binary — so this always runs the full pass.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app), err)]
pub async fn validate_pack_dir(
    dir: PathBuf,
    app: AppHandle,
) -> Result<PackValidationReport, String> {
    let progress = validation_progress_emitter(app);
    tokio::task::spawn_blocking(move || validate_pack_dir_impl(&dir, true, &progress))
        .await
        .map_err(|e| format!("pack validation task panicked: {e}"))?
        .pipe(Ok)
}

/// Builds the self-containing `.zip` from the chosen folder. `manifest.json`
/// is the build's source of truth — the wizard authors it in the Manifest
/// step (where the stable `id` is generated once). Emits
/// [`PackBuildProgress`] events to the frontend while the disk pass runs
/// (one per packed file, plus a final 100% tick). Returns an
/// [`ArtifactHash`] so the wizard can immediately render the
/// `index.json` envelope without a separate hash call.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(pack_work), err)]
pub async fn build_pack(
    dir: PathBuf,
    out_path: PathBuf,
    app: AppHandle,
    pack_work: State<'_, PackWork>,
) -> Result<ArtifactHash, String> {
    let _work = pack_work.begin().await;
    let progress = progress_emitter(app);
    let result: PackBuildOutput =
        tokio::task::spawn_blocking(move || build_pack_from_dir(&dir, &out_path, &progress))
            .await
            .map_err(|e| format!("pack build task panicked: {e}"))?
            .map_err(|e| e.to_string())?;

    Ok(ArtifactHash {
        checksum: result.checksum,
        file_size_bytes: result.file_size_bytes,
    })
}

/// Minimum gap between progress events sent to the frontend. The
/// underlying passes tick per-file (or per-128-file batch), which on a
/// pack with thousands of small clips fires far faster than any UI could
/// usefully redraw — each event is a Tauri IPC round-trip plus a Svelte
/// state update, so emitting every tick pegs a CPU core on event
/// dispatch/serialisation alone. Gating to ~10 emits/sec keeps the UI
/// visibly live without the overhead; the final (done == total) tick
/// always bypasses the gate so the bar never appears stuck below 100%.
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(500);

/// Decides whether a progress tick should reach the frontend, and whether
/// the throttle's `last_emit` timestamp should advance as a result.
///
/// `is_final` (`done >= total` with a nonzero `total`) always emits — the
/// bar must never appear stuck below 100% — but deliberately does **not**
/// advance `last_emit`, matching the original inline logic (a terminal tick
/// is never followed by another one, so there is nothing to throttle
/// against). A non-final tick emits (and advances `last_emit`) only once
/// [`PROGRESS_EMIT_INTERVAL`] has elapsed since the last one.
///
/// `Some(advance)` ⇒ emit, and update the stored timestamp iff `advance`.
/// `None` ⇒ skip this tick entirely.
fn should_emit_progress(is_final: bool, last_emit: Option<Instant>, now: Instant) -> Option<bool> {
    if is_final {
        return Some(false);
    }
    match last_emit {
        Some(t) if now.duration_since(t) < PROGRESS_EMIT_INTERVAL => None,
        _ => Some(true),
    }
}

/// Builds a closure that emits [`PackBuildProgress`] to the frontend. The
/// callback receives `(bytes_done, bytes_total, files_done, files_total)`;
/// the byte pair matches `progress_emitter` in `commands/repositories.rs`
/// (download progress). Emission is time-throttled — see
/// [`should_emit_progress`].
fn progress_emitter(app: AppHandle) -> impl Fn(u64, Option<u64>, u32, u32) + Send + Sync + 'static {
    let last_emit: Mutex<Option<Instant>> = Mutex::new(None);
    move |done, total, files_done, files_total| {
        let is_final = files_total > 0 && files_done >= files_total;
        let now = Instant::now();
        let mut last = last_emit.lock().unwrap();
        let Some(advance) = should_emit_progress(is_final, *last, now) else {
            return;
        };
        if advance {
            *last = Some(now);
        }
        drop(last);
        let _ = PackBuildProgress {
            done,
            total,
            files_done,
            files_total,
        }
        .emit(&app);
    }
}

/// Builds a closure that emits [`PackValidationProgress`] to the frontend.
/// The callback receives `(done, total)` file counts. Emission is
/// time-throttled — see [`should_emit_progress`].
fn validation_progress_emitter(app: AppHandle) -> impl Fn(u32, u32) + Send + Sync + 'static {
    let last_emit: Mutex<Option<Instant>> = Mutex::new(None);
    move |done, total| {
        let is_final = total > 0 && done >= total;
        let now = Instant::now();
        let mut last = last_emit.lock().unwrap();
        let Some(advance) = should_emit_progress(is_final, *last, now) else {
            return;
        };
        if advance {
            *last = Some(now);
        }
        drop(last);
        let _ = PackValidationProgress { done, total }.emit(&app);
    }
}

/// Tiny extension trait so the `validate_pack_dir_command` body can chain
/// `.pipe(Ok)` instead of an awkward `Ok(validate_pack_dir(...))`.
trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}

impl<T> Pipe for T {}

#[cfg(test)]
mod tests {
    use super::*;

    // -- should_emit_progress -------------------------------------------------

    #[test]
    fn final_tick_always_emits_without_advancing_the_throttle() {
        let now = Instant::now();
        let recent = now;
        assert_eq!(should_emit_progress(true, Some(recent), now), Some(false));
        assert_eq!(should_emit_progress(true, None, now), Some(false));
    }

    #[test]
    fn first_non_final_tick_emits_and_advances() {
        assert_eq!(
            should_emit_progress(false, None, Instant::now()),
            Some(true)
        );
    }

    #[test]
    fn non_final_tick_within_the_interval_is_skipped() {
        let last = Instant::now();
        let now = last; // effectively 0 elapsed, well under the interval.
        assert_eq!(should_emit_progress(false, Some(last), now), None);
    }

    #[test]
    fn non_final_tick_after_the_interval_emits_and_advances() {
        let last = Instant::now()
            .checked_sub(PROGRESS_EMIT_INTERVAL + Duration::from_millis(1))
            .unwrap();
        assert_eq!(
            should_emit_progress(false, Some(last), Instant::now()),
            Some(true)
        );
    }

    // -- ArtifactHash size clamping -------------------------------------------

    #[test]
    fn artifact_size_round_trips_in_range() {
        let hash = ArtifactHash {
            checksum: "abc123".to_owned(),
            file_size_bytes: 123_456,
        };
        let json = serde_json::to_value(&hash).unwrap();
        assert_eq!(json["file_size_bytes"], 123_456);
        let back: ArtifactHash = serde_json::from_value(json).unwrap();
        assert_eq!(back.file_size_bytes, 123_456);
    }

    #[test]
    fn artifact_size_clamps_above_u32_max_on_serialize() {
        let hash = ArtifactHash {
            checksum: "abc123".to_owned(),
            file_size_bytes: (u32::MAX as u64) + 1000,
        };
        let json = serde_json::to_value(&hash).unwrap();
        assert_eq!(json["file_size_bytes"], u32::MAX);
    }

    #[test]
    fn artifact_size_widens_from_u32_on_deserialize() {
        let json = serde_json::json!({
            "checksum": "abc123",
            "file_size_bytes": u32::MAX,
        });
        let hash: ArtifactHash = serde_json::from_value(json).unwrap();
        assert_eq!(hash.file_size_bytes, u32::MAX as u64);
    }

    // -- read_pack_summary -----------------------------------------------------

    #[tokio::test]
    async fn read_pack_summary_reports_absent_manifest_and_optional_files() {
        let dir = tempfile::tempdir().unwrap();
        let summary = read_pack_summary(dir.path().to_path_buf()).await.unwrap();
        assert!(summary.manifest.is_none());
        assert!(!summary.has_preset);
        assert!(!summary.has_plugin);
        assert!(!summary.has_settings);
        assert!(summary.cover.is_none());
    }

    #[tokio::test]
    async fn read_pack_summary_detects_present_marker_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("preset.json"), b"{}").unwrap();
        std::fs::write(dir.path().join("settings.json"), b"{}").unwrap();
        let summary = read_pack_summary(dir.path().to_path_buf()).await.unwrap();
        assert!(summary.has_preset);
        assert!(summary.has_settings);
        assert!(!summary.has_plugin);
    }
}
