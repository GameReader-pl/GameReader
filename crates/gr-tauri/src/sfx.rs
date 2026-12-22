//! One-shot UI sound effects.
//!
//! Short UI clips (`clik`, `pop`, `vol`, `speed`, `error`, ...) share a single
//! persistent `rodio` output stream on a dedicated OS thread. Each clip is
//! decoded to mono 48 kHz PCM once and cached in memory; subsequent plays only
//! send a command to the worker thread, which appends the already-decoded PCM to
//! the shared player. This matches the `gr-audio` pattern of a long-lived stream
//! and control loop instead of opening a new audio device and spawning a new OS
//! thread for every short click.

use std::collections::HashMap;
use std::num::{NonZeroU16, NonZeroU32};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tauri::Manager;

/// Cap on the command channel to the UI-sfx worker thread. A UI click burst
/// larger than this means the audio thread is wedged, so dropping the oldest
/// unprocessed commands is acceptable.
const COMMAND_CAP: usize = 32;

/// The UI-sfx-relevant slice of [`gr_core::SoundSettings`], cached in managed
/// state so synchronous `play_by_name` calls from hotkey handlers can decide
/// whether and how loud to play without touching the async runtime.
#[derive(Debug, Clone, Copy)]
pub struct SfxRuntime {
    /// Global sfx kill-switch for every UI effect.
    pub enabled: bool,
    /// Global sfx volume `[0, 100]`.
    pub volume: u8,
}

impl SfxRuntime {
    #[must_use]
    pub fn volume_factor(self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        f32::from(self.volume.min(100)) / 100.0
    }
}

/// Cached, sync-readable copy of the SFX settings plus the persistent UI-sfx
/// engine handle. Populated at the end of `setup` so hotkey handlers can read
/// the settings without touching the async runtime, and updated on every
/// `update_sound_settings` so volume and global-toggle changes apply live.
pub struct SfxState {
    pub runtime: Arc<Mutex<SfxRuntime>>,
    engine: Mutex<Option<SfxEngine>>,
    output: gr_audio::OutputPreference,
}

impl SfxState {
    pub fn new(runtime: SfxRuntime, output: gr_audio::OutputPreference) -> Self {
        Self {
            runtime: Arc::new(Mutex::new(runtime)),
            engine: Mutex::new(None),
            output,
        }
    }
}

struct SfxEngine {
    tx: SyncSender<SfxCommand>,
}

enum SfxCommand {
    Play { name: String, volume_factor: f32 },
}

/// Resolves the directory holding the sfx `*.opus` files. In production builds
/// that is `<resource_dir>/sfx/`; in debug builds we also try
/// `CARGO_MANIFEST_DIR/../../resources/sfx/` so the folder is reachable
/// without a `tauri build` step.
pub fn sfx_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    if let Ok(rd) = app.path().resource_dir() {
        let candidate = rd.join("sfx");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    #[cfg(debug_assertions)]
    {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/sfx");
        if dev.is_dir() {
            return Some(dev);
        }
    }
    None
}

/// Convenience wrapper for firing a named `resources/sfx/<name>.opus` sound
/// from an async command or a synchronous hotkey handler.
///
/// A single persistent audio thread is lazily spawned on first use. The clip
/// is decoded once and cached; later plays only enqueue a pre-decoded buffer.
/// This never blocks the caller on the audio device.
///
/// Honours the global sfx settings: returns early when `sfx_enabled` is off,
/// and scales `volume_factor` by the global `sfx_volume`. Anti-spam: the same
/// sound name is throttled so it never plays more often than every
/// [`SOUND_RATE_LIMIT`]. Holding a shortcut down fires many nudges; only the
/// first one in each window produces audio.
pub fn play_by_name(app: &tauri::AppHandle, name: &str, volume_factor: f32) {
    // Read the live sfx settings synchronously (managed state). If unavailable
    // (e.g. before setup) default to enabled at full volume.
    let runtime = app
        .try_state::<SfxState>()
        .map(|s| *s.runtime.lock())
        .unwrap_or(SfxRuntime {
            enabled: true,
            volume: 100,
        });
    let volume_factor = runtime.volume_factor() * volume_factor;
    if volume_factor <= 0.0 {
        return;
    }

    let now = Instant::now();
    let mut last_played = LAST_SFX_PLAYED.lock();
    let allowed = last_played
        .get(name)
        .map(|last| now.duration_since(*last) >= SOUND_RATE_LIMIT)
        .unwrap_or(true);
    if !allowed {
        return;
    }
    last_played.insert(name.to_owned(), now);

    let Some(state) = app.try_state::<SfxState>() else {
        return;
    };
    let mut engine_guard = state.engine.lock();
    if engine_guard.is_none() {
        let Some(dir) = sfx_dir(app) else {
            return;
        };
        *engine_guard = spawn_engine(dir, state.output.clone());
    }
    let Some(engine) = engine_guard.as_ref() else {
        return;
    };
    let _ = engine.tx.try_send(SfxCommand::Play {
        name: name.to_owned(),
        volume_factor,
    });
}

/// Minimum gap between two plays of the *same* sound name, to stop a held
/// shortcut or rapid clicking from stacking commands.
const SOUND_RATE_LIMIT: Duration = Duration::from_millis(250);

/// Per-name timestamp of the last play, guarding against sound spam. A
/// `parking_lot::Mutex` keeps it cheap and uncontended in the common case.
static LAST_SFX_PLAYED: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Spawns the persistent UI-sfx worker thread and returns the command sender.
fn spawn_engine(dir: PathBuf, output: gr_audio::OutputPreference) -> Option<SfxEngine> {
    let (tx, rx) = mpsc::sync_channel(COMMAND_CAP);
    thread::Builder::new()
        .name("gr-sfx".into())
        .spawn(move || sfx_worker(dir, rx, output))
        .map_err(|e| {
            tracing::warn!(error = %e, "sfx: failed to spawn UI-sfx worker thread");
        })
        .ok()?;
    Some(SfxEngine { tx })
}

/// Worker thread that owns the non-`Send` rodio output device and a cache of
/// decoded PCM buffers. Receives `SfxCommand::Play`, immediately sets the
/// shared player's volume and appends the cached clip. `player.stop()` is
/// called before each append so a spammed burst does not queue up and play back
/// seconds later; the latest click always wins and there is no per-click OS
/// thread or device open.
fn sfx_worker(dir: PathBuf, rx: Receiver<SfxCommand>, output: gr_audio::OutputPreference) {
    // Keep the worker alive if no endpoint exists on the first click. A later
    // click retries instead of leaving a permanently disconnected sender.
    let mut endpoint: Option<(gr_audio::OutputRouter, rodio::Player)> = None;
    let mut cache: HashMap<String, Arc<Vec<f32>>> = HashMap::new();

    loop {
        if let Some((router, _)) = endpoint.as_mut() {
            router.refresh();
        }
        let command = match rx.recv_timeout(gr_audio::OUTPUT_CHECK_INTERVAL) {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        };
        if endpoint.is_none() {
            match gr_audio::OutputRouter::new(output.clone()) {
                Ok(router) => {
                    let player = rodio::Player::connect_new(router.mixer());
                    endpoint = Some((router, player));
                }
                Err(error) => {
                    tracing::warn!(%error, "sfx: output unavailable");
                    continue;
                }
            }
        }
        let Some((_, player)) = endpoint.as_ref() else {
            continue;
        };
        let SfxCommand::Play {
            name,
            volume_factor,
        } = command;
        play_cached(name, volume_factor, &dir, &mut cache, player);
        // Drain any burst immediately so the last command wins without the
        // 100 ms polling latency that caused the original "spam then play" lag.
        while let Ok(SfxCommand::Play {
            name,
            volume_factor,
        }) = rx.try_recv()
        {
            play_cached(name, volume_factor, &dir, &mut cache, player);
        }
    }
}

fn play_cached(
    name: String,
    volume_factor: f32,
    dir: &Path,
    cache: &mut HashMap<String, Arc<Vec<f32>>>,
    player: &rodio::Player,
) {
    let pcm = cache.entry(name.clone()).or_insert_with(|| {
        decode_pcm(dir, &name)
            .map(Arc::new)
            .unwrap_or_else(|| Arc::new(Vec::new()))
    });
    if pcm.is_empty() {
        tracing::debug!(name, "sfx: cached clip is empty (decode failed)");
        return;
    }
    player.stop();
    player.set_volume(volume_factor.clamp(0.0, 1.0));
    player.append(mono_samples_buffer(pcm.to_vec()));
}

fn decode_pcm(dir: &Path, name: &str) -> Option<Vec<f32>> {
    let path = dir.join(format!("{name}.opus"));
    let bytes = std::fs::read(&path).ok()?;
    gr_opus::decode_clip(&bytes)
}

/// Wraps decoded mono PCM at [`gr_opus::SAMPLE_RATE_HZ`] into a rodio source.
fn mono_samples_buffer(pcm: Vec<f32>) -> rodio::buffer::SamplesBuffer {
    rodio::buffer::SamplesBuffer::new(
        NonZeroU16::new(1).unwrap(),
        NonZeroU32::new(gr_opus::SAMPLE_RATE_HZ).unwrap(),
        pcm,
    )
}
