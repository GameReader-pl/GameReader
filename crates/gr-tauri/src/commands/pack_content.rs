//! Content-authoring commands for the wizard's Napisy (Subtitles) and Audio
//! steps: read/write `subtitles.json`, convert plain text into entries, list /
//! import / remove audio clips, and preview a clip **on the backend** through
//! rodio (no clip bytes cross the Tauri boundary).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use gr_core::AUDIO_DIR;
use gr_devtools::{
    import_pack_clips as import_pack_clips_impl, list_pack_clips as list_pack_clips_impl,
    plan_audio_import, read_pack_subtitles as read_pack_subtitles_impl, read_subtitles_from_path,
    remove_pack_clip as remove_pack_clip_impl, subtitles_from_lines as subtitles_from_lines_impl,
    write_pack_subtitles as write_pack_subtitles_impl, AudioImportOptions, AudioScanSummary,
    ClipImportItem, ClipImportOutcome, ClipImportResult, ClipImportTimings, SubtitleEntryDto,
};
use parking_lot::Mutex;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::command_error;
use crate::pack_builder_events::{PackImportProgress, PackPreviewEnded, PackScanProgress};
use crate::pack_work::PackWork;

/// Reads the pack's `subtitles.json` (empty list when absent).
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_pack_subtitles(dir: PathBuf) -> Result<Vec<SubtitleEntryDto>, String> {
    match tokio::task::spawn_blocking(move || read_pack_subtitles_impl(&dir)).await {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Loads subtitles from an arbitrary `.json`/`.txt` file the dev pointed at.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn read_subtitles_file(path: PathBuf) -> Result<Vec<SubtitleEntryDto>, String> {
    match tokio::task::spawn_blocking(move || read_subtitles_from_path(&path)).await {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Writes the edited subtitle rows back to `subtitles.json`.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(entries), err)]
pub async fn write_pack_subtitles(
    dir: PathBuf,
    entries: Vec<SubtitleEntryDto>,
) -> Result<(), String> {
    match tokio::task::spawn_blocking(move || write_pack_subtitles_impl(&dir, &entries)).await {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Converts pasted plain text (one subtitle per line) into id/text entries.
/// Pure — no disk access; the frontend writes the result via
/// [`write_pack_subtitles`].
/// Converts pasted plain text (one subtitle per line) into id/text entries.
/// `language` controls the JSON key: `None` writes `text`, `Some("pl")` writes
/// `text_pl`, `Some("en")` writes `text_en`, etc.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(text))]
pub async fn subtitles_from_lines(
    text: String,
    language: Option<String>,
) -> Result<Vec<SubtitleEntryDto>, String> {
    tracing::info!(language = ?language, text_len = text.len(), "subtitles_from_lines called");
    Ok(subtitles_from_lines_impl(&text, language.as_deref()))
}

/// Stems of the `.opus` clips already present in the pack's `audio/` folder.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn list_pack_clips(dir: PathBuf) -> Result<Vec<String>, String> {
    match tokio::task::spawn_blocking(move || list_pack_clips_impl(&dir)).await {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

const FAILURE_SAMPLE_CAP: usize = 50;

/// Outcome of [`transcode_audio_sources`] — the scan it re-ran, plus what
/// the conversion did.
#[derive(Debug, Clone, Serialize, Type)]
pub struct TranscodeSummary {
    pub scan: AudioScanSummary,
    pub transcoded_ok: u32,
    pub transcoded_failed: u32,
    /// At most [`FAILURE_SAMPLE_CAP`] failures, for diagnosis.
    pub failures: Vec<ClipImportOutcome>,
    /// `None` when there was nothing to convert.
    pub timings: Option<ClipImportTimings>,
    /// Set when a pre-existing `audio/` folder held files that weren't
    /// `.opus` and was moved aside — see [`move_foreign_audio_dir_aside`].
    pub backup_dir: Option<String>,
}

/// Walks `paths` (files and/or folders, recursively), matching each source
/// file's name against the pack's subtitle ids, and reports what a transcode
/// *would* do. Converts nothing.
///
/// Split from [`transcode_audio_sources`] because the two operations differ
/// by three orders of magnitude: walking a 150k-file folder takes about a
/// second, converting it takes half an hour. Fusing them into "pick a
/// folder" made choosing the wrong folder a thirty-minute commitment, with
/// no way to see what was about to happen.
///
/// The file list never crosses the IPC bridge in either direction — matching
/// is a set lookup per file, and the subtitle ids come off the pack's own
/// `subtitles.json`, which the wizard has already written by the time this
/// step is reachable.
///
/// Emits [`PackScanProgress`] while it walks.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app), err)]
pub async fn scan_audio_sources(
    dir: PathBuf,
    paths: Vec<PathBuf>,
    options: AudioImportOptions,
    app: AppHandle,
) -> Result<AudioScanSummary, String> {
    match tokio::task::spawn_blocking(move || {
        plan_audio_import(&dir, &paths, &options, &|scanned, matched| {
            let _ = PackScanProgress { scanned, matched }.emit(&app);
        })
        .map(|plan| plan.summary)
    })
    .await
    {
        Ok(value) => value,
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Imports the reviewed plan into `audio/<id>.opus`. Revalidates its fingerprint
/// before writing; selected silence processing also re-encodes current clips.
///
/// Re-walks `paths` rather than carrying state over from
/// [`scan_audio_sources`]: the walk is ~1s against a half-hour conversion,
/// and a stateless command can't go stale against a folder that changed
/// underneath it.
///
/// Emits [`PackScanProgress`] during the walk, then [`PackImportProgress`]
/// during the conversion.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, pack_work), err)]
pub async fn transcode_audio_sources(
    dir: PathBuf,
    paths: Vec<PathBuf>,
    options: AudioImportOptions,
    fingerprint: String,
    app: AppHandle,
    pack_work: State<'_, PackWork>,
) -> Result<TranscodeSummary, String> {
    let _work = pack_work.begin().await;
    let progress = import_progress_emitter(app.clone());
    match tokio::task::spawn_blocking(move || {
        transcode_impl(&dir, &paths, &options, &fingerprint, &app, &progress)
    })
    .await
    {
        Ok(value) => value,
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

fn transcode_impl(
    dir: &Path,
    paths: &[PathBuf],
    options: &AudioImportOptions,
    fingerprint: &str,
    app: &AppHandle,
    progress: &(dyn Fn(u32, u32) + Send + Sync),
) -> Result<TranscodeSummary, String> {
    let plan = plan_audio_import(dir, paths, options, &|scanned, matched| {
        let _ = PackScanProgress { scanned, matched }.emit(app);
    })?;
    if plan.summary.fingerprint != fingerprint {
        return Err("Pliki lub napisy zmieniły się od podglądu. Zeskanuj źródła ponownie.".into());
    }
    if !plan.summary.problems.is_empty() {
        return Err(plan.summary.problems.join("\n"));
    }
    let scan = plan.summary;
    let mut items = plan.items;
    let old_audio = dir.join(AUDIO_DIR).canonicalize().ok();
    let backup_dir = if items.is_empty() {
        None
    } else {
        move_foreign_audio_dir_aside(dir)?
    };
    if let (Some(old_audio), Some(backup)) = (old_audio, &backup_dir) {
        for item in &mut items {
            if let Ok(relative) = Path::new(&item.source).strip_prefix(&old_audio) {
                item.source = Path::new(backup)
                    .join(relative)
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }

    if items.is_empty() {
        return Ok(TranscodeSummary {
            scan,
            transcoded_ok: 0,
            transcoded_failed: 0,
            failures: Vec::new(),
            timings: None,
            backup_dir,
        });
    }

    let result = import_pack_clips_impl(dir, &items, progress).map_err(command_error)?;
    let transcoded_ok = result.outcomes.iter().filter(|o| o.ok).count() as u32;
    let failures: Vec<ClipImportOutcome> = result
        .outcomes
        .iter()
        .filter(|o| !o.ok)
        .take(FAILURE_SAMPLE_CAP)
        .cloned()
        .collect();

    tracing::info!(transcoded_ok, failed = items.len() as u32 - transcoded_ok, mapping = ?options.mapping, "audio import completed");
    Ok(TranscodeSummary {
        transcoded_failed: items.len() as u32 - transcoded_ok,
        scan,
        transcoded_ok,
        failures,
        timings: Some(result.timings),
        backup_dir,
    })
}

/// `audio/` is supposed to hold nothing but the pack's own `.opus` clips.
/// If it contains anything else — typically because someone pointed the
/// wizard at a folder of source `.wav`s, or copied sources in by hand —
/// rename the whole folder to `audio_backup` (or `audio_backup_2`, …) and
/// retain existing Opus clips in the new folder, so converted output is never
/// interleaved with foreign files.
///
/// Returns the backup path when a rename happened. Nothing is ever deleted.
fn move_foreign_audio_dir_aside(dir: &Path) -> Result<Option<String>, String> {
    let audio_dir = dir.join(AUDIO_DIR);
    let Ok(entries) = std::fs::read_dir(&audio_dir) else {
        return Ok(None); // absent is fine; it gets created by the import
    };

    let has_foreign_file = entries.flatten().any(|entry| {
        entry.file_type().map(|t| t.is_file()).unwrap_or(false)
            && !entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("opus"))
    });
    if !has_foreign_file {
        return Ok(None);
    }

    let backup = free_backup_path(dir);
    std::fs::rename(&audio_dir, &backup).map_err(|e| {
        format!(
            "nie udało się przenieść folderu {} do {}: {e}",
            audio_dir.display(),
            backup.display()
        )
    })?;
    std::fs::create_dir_all(&audio_dir).map_err(|e| {
        format!(
            "nie udało się utworzyć folderu {}: {e}",
            audio_dir.display()
        )
    })?;
    // Keep existing clips available even when the plan skips them as current.
    // The backup retains the originals if a later conversion fails.
    for entry in std::fs::read_dir(&backup).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map_err(|e| e.to_string())?.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("opus"))
        {
            std::fs::copy(entry.path(), audio_dir.join(entry.file_name()))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(Some(backup.to_string_lossy().into_owned()))
}

fn free_backup_path(dir: &Path) -> PathBuf {
    let first = dir.join("audio_backup");
    if !first.exists() {
        return first;
    }
    // Bounded so a pathological directory can't spin here; past the limit
    // the last candidate is reused and the rename fails with a real error
    // rather than hanging.
    for n in 2..1000 {
        let candidate = dir.join(format!("audio_backup_{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join("audio_backup_999")
}

/// Removes a single clip (`audio/<id>.opus`). Missing file is a no-op.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(err)]
pub async fn remove_pack_clip(dir: PathBuf, id: String) -> Result<(), String> {
    match tokio::task::spawn_blocking(move || remove_pack_clip_impl(&dir, &id)).await {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Imports/transcodes source audio into `audio/<id>.opus` for each item
/// (symphonia decode + `gr-opus` encode, in-process, no external tool) and
/// emits [`PackImportProgress`] while the batch runs. Returns the per-item
/// outcomes plus aggregate wall-clock timings (first 1000 files + total +
/// file count) so the wizard can render the conversion summary.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, items, pack_work), err)]
pub async fn import_pack_clips(
    dir: PathBuf,
    items: Vec<ClipImportItem>,
    app: AppHandle,
    pack_work: State<'_, PackWork>,
) -> Result<ClipImportResult, String> {
    let _work = pack_work.begin().await;
    let progress = import_progress_emitter(app);
    match tokio::task::spawn_blocking(move || import_pack_clips_impl(&dir, &items, &progress)).await
    {
        Ok(value) => value.map_err(command_error),
        Err(e) => Err(format!("pack content task panicked: {e}")),
    }
}

/// Plays `audio/<id>.opus` on the backend audio device.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, player), err)]
pub async fn preview_pack_clip(
    dir: PathBuf,
    id: String,
    app: AppHandle,
    player: State<'_, PreviewPlayer>,
) -> Result<(), String> {
    let path = dir.join(AUDIO_DIR).join(format!("{id}.opus"));
    if !path.is_file() {
        return Err(format!("brak pliku audio: {}", path.display()));
    }
    player.play(&app, id, path)
}

/// Stops any clip currently previewing.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(player))]
pub async fn stop_pack_preview(player: State<'_, PreviewPlayer>) -> Result<(), String> {
    player.stop();
    Ok(())
}

/// Minimum gap between import progress events (same rationale as the build /
/// validation emitters — one IPC round-trip per event).
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(500);
const PROGRESS_EMIT_INTERVAL_NANOS: u64 = PROGRESS_EMIT_INTERVAL.as_nanos() as u64;

/// Rate-limits import progress events to one per [`PROGRESS_EMIT_INTERVAL`].
///
/// Lock-free, unlike the build/validation emitters: this one is called by
/// every rayon worker after *every* file, so it is the only cross-thread
/// serialization point on the import's per-file path — and the faster the
/// transcode gets, the more that matters. The state is a single
/// nanos-since-`origin` timestamp; a worker that loses the CAS just skips
/// its emit, which is exactly the intended behaviour for a rate limiter.
fn import_progress_emitter(app: AppHandle) -> impl Fn(u32, u32) + Send + Sync + 'static {
    let origin = Instant::now();
    let last_emit_nanos = AtomicU64::new(0);
    move |done, total| {
        let is_final = total > 0 && done >= total;
        if !is_final {
            let now = origin.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
            let last = last_emit_nanos.load(Ordering::Relaxed);
            // `last == 0` is the "nothing emitted yet" state, so the first
            // caller always passes.
            if last != 0 && now.saturating_sub(last) < PROGRESS_EMIT_INTERVAL_NANOS {
                return;
            }
            if last_emit_nanos
                .compare_exchange(last, now.max(1), Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
            {
                // Another worker emitted for this window; one event is
                // enough.
                return;
            }
        }
        let _ = PackImportProgress { done, total }.emit(&app);
    }
}

// ------------------------------------------------------------------------
// Backend clip preview
// ------------------------------------------------------------------------

/// Command sent to the dedicated preview thread.
enum PreviewCommand {
    Play { id: String, path: PathBuf },
    Stop,
}

/// Managed state driving backend clip preview. The rodio device sink is not
/// `Send`, so it lives entirely on a dedicated OS thread; this state just holds
/// the channel to it. The thread is spawned lazily on first preview so the
/// audio device isn't opened unless a dev actually previews a clip.
pub struct PreviewPlayer {
    tx: Mutex<Option<Sender<PreviewCommand>>>,
}

impl PreviewPlayer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tx: Mutex::new(None),
        }
    }

    fn send(&self, app: &AppHandle, command: PreviewCommand) -> Result<(), String> {
        let mut guard = self.tx.lock();
        if guard.is_none() {
            let (tx, rx) = mpsc::channel::<PreviewCommand>();
            let thread_app = app.clone();
            std::thread::Builder::new()
                .name("gr-preview".into())
                .spawn(move || preview_thread(thread_app, &rx))
                .map_err(|e| format!("nie udało się uruchomić wątku podglądu: {e}"))?;
            *guard = Some(tx);
        }
        guard
            .as_ref()
            .expect("sender set above")
            .send(command)
            .map_err(|_| "wątek podglądu audio zakończył się".to_owned())
    }

    fn play(&self, app: &AppHandle, id: String, path: PathBuf) -> Result<(), String> {
        self.send(app, PreviewCommand::Play { id, path })
    }

    fn stop(&self) {
        // Best-effort, and deliberately not routed through `send`: stopping
        // nothing must not spawn the thread and open the audio device.
        let guard = self.tx.lock();
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(PreviewCommand::Stop);
        }
    }
}

impl Default for PreviewPlayer {
    fn default() -> Self {
        Self::new()
    }
}

/// Poll interval while a clip plays. The thread must stay responsive to
/// Stop/Play commands, so it cannot block on `Player::sleep_until_end`;
/// polling `Player::empty` is what lets a clip's natural end be reported.
const PREVIEW_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Takes the playing clip's id once its player has run out of samples.
///
/// Separate from the thread so the end rule — and the "only the still-current
/// clip is reported" pairing — is unit-testable without an audio device.
fn take_finished_clip(current: &mut Option<(String, rodio::Player)>) -> Option<String> {
    // `Player::empty` is `sound_count == 0`, which rodio's `Done` wrapper
    // decrements exactly when the appended source yields its last sample.
    current
        .take_if(|(_, player)| player.empty())
        .map(|(id, _)| id)
}

/// Owns the rodio device sink and the currently-playing clip. Replacing or
/// dropping the `Player` disconnects it from the mixer and stops playback, so
/// "stop" / "play a new clip" are just `current = None` / a fresh `Player`.
fn preview_thread(app: AppHandle, rx: &std::sync::mpsc::Receiver<PreviewCommand>) {
    let sink = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => sink,
        Err(e) => {
            tracing::warn!(error = %e, "preview: could not open audio device");
            return;
        }
    };
    // Holds the currently-playing clip's player across loop iterations so audio
    // keeps flowing between commands, plus its id so a natural end can name the
    // clip it reports — the UI must not clear a row that has since been
    // replayed. Taking + dropping the player stops playback (it disconnects
    // from the mixer on drop).
    let mut current: Option<(String, rodio::Player)> = None;

    loop {
        // While a clip plays, wake at least once per poll interval so its end
        // is noticed; otherwise block until the next command. A command that
        // arrived in the same window is drained first, so a replay queued right
        // as the previous clip ended cannot be reported as its end.
        let command = if current.is_some() {
            match rx.recv_timeout(PREVIEW_POLL_INTERVAL) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => rx.try_recv().ok(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        };

        match command {
            Some(PreviewCommand::Play { id, path }) => {
                drop(current.take()); // stop whatever was playing
                match decode_clip(&path) {
                    Ok(source) => {
                        let player = rodio::Player::connect_new(sink.mixer());
                        player.append(source);
                        current = Some((id, player));
                    }
                    Err(e) => {
                        tracing::warn!(path = %path.display(), error = %e, "preview: decode failed");
                        // The row already switched to its playing state, so a
                        // decode failure has to release it too.
                        let _ = PackPreviewEnded { id }.emit(&app);
                    }
                }
            }
            Some(PreviewCommand::Stop) => drop(current.take()),
            None => {
                if let Some(id) = take_finished_clip(&mut current) {
                    let _ = PackPreviewEnded { id }.emit(&app);
                }
            }
        }
    }
}

fn decode_clip(path: &std::path::Path) -> Result<rodio::buffer::SamplesBuffer, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let samples = gr_opus::decode_clip(&bytes).ok_or("nie udało się zdekodować klipu Opus")?;
    Ok(rodio::buffer::SamplesBuffer::new(
        rodio::nz!(1),
        rodio::nz!(48_000),
        samples,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A detached `Player` needs no audio device, so the end rule can be
    /// exercised directly: `empty` stays false while the clip plays and flips
    /// once its samples are consumed.
    #[test]
    fn finished_clip_is_taken_only_after_its_samples_run_out() {
        let (player, source) = rodio::Player::new();
        player.append(rodio::buffer::SamplesBuffer::new(
            rodio::nz!(1),
            rodio::nz!(48_000),
            vec![0.0; 4],
        ));
        let mut current = Some(("clip".to_owned(), player));

        assert_eq!(take_finished_clip(&mut current), None, "still playing");
        assert!(current.is_some(), "the clip is kept while it plays");

        // Drain the queue the way the device thread would. The extra pulls
        // past the clip's samples are what let `Done` observe the source's end
        // and decrement the player's sound count.
        let mut output = source;
        for _ in 0..8 {
            let _ = output.next();
        }
        assert_eq!(take_finished_clip(&mut current), Some("clip".to_owned()));
        assert!(current.is_none(), "the finished clip is released");
        assert_eq!(take_finished_clip(&mut current), None, "nothing to report");
    }

    #[test]
    fn stop_before_the_end_reports_nothing_on_the_next_poll() {
        let mut current: Option<(String, rodio::Player)> = None;
        assert_eq!(take_finished_clip(&mut current), None);
    }

    #[test]
    fn foreign_files_move_the_audio_dir_aside() {
        let root = tempfile::tempdir().unwrap();
        let audio = root.path().join("audio");
        fs::create_dir(&audio).unwrap();
        fs::write(audio.join("keep.opus"), b"x").unwrap();
        fs::write(audio.join("source.wav"), b"x").unwrap();

        let backup = move_foreign_audio_dir_aside(root.path()).unwrap();
        let backup = std::path::PathBuf::from(backup.expect("a .wav in audio/ triggers a backup"));

        assert!(backup.join("source.wav").is_file(), "nothing is deleted");
        assert!(backup.join("keep.opus").is_file());
        assert!(audio.is_dir(), "a fresh empty audio/ replaces it");
        assert_eq!(fs::read_dir(&audio).unwrap().count(), 1);
        assert_eq!(fs::read(audio.join("keep.opus")).unwrap(), b"x");

        // A clean audio/ is left alone.
        fs::write(audio.join("a.opus"), b"x").unwrap();
        assert_eq!(move_foreign_audio_dir_aside(root.path()).unwrap(), None);
        assert!(audio.join("a.opus").is_file());

        // A second offence picks a fresh name rather than clobbering.
        fs::write(audio.join("another.wav"), b"x").unwrap();
        let second = move_foreign_audio_dir_aside(root.path()).unwrap().unwrap();
        assert!(second.ends_with("audio_backup_2"), "got {second}");
        assert!(root
            .path()
            .join("audio_backup")
            .join("source.wav")
            .is_file());
    }
}
