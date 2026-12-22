//! [`RodioAudioEngine`]: a concrete [`gr_core::AudioEngine`] that owns a
//! dedicated OS thread running the playback control loop.
//!
//! Threading model: the output device is `!Send` and must be opened on the
//! audio thread. The spawn + readiness handshake happens inside
//! [`tokio::task::spawn_blocking`] so the async runtime isn't blocked while
//! the device opens. Once initialised, [`AudioEngine::play`] only sends a
//! command over an `mpsc` channel and returns immediately.
//! [`AudioEngine::shutdown`] sends `Shutdown` and joins the thread via
//! `spawn_blocking`.

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use async_trait::async_trait;
use gr_core::{AudioClip, AudioDucking, AudioEngine, PlaybackInfo, SessionError, SoundSettings};

use crate::audio_thread::{audio_thread, Command};
use crate::stretch_source::StretchHandle;
use crate::tempo::choose_clip_speed;
use crate::OutputPreference;

/// Bound on the command channel feeding the audio thread. Sized generously so
/// a burst of lines never drops audio; the audio thread drains all queued
/// commands every wake, so it can only fill if the thread is wedged.
const COMMAND_CHANNEL_CAP: usize = 256;

/// Plays subtitle clips through the default output device on a dedicated
/// thread. See the module-level docs for the threading model and the
/// private `audio_thread` module for the control loop.
pub struct RodioAudioEngine {
    sound: SoundSettings,
    output: OutputPreference,
    ducking: Arc<dyn AudioDucking>,
    tx: Mutex<Option<SyncSender<Command>>>,
    /// Producer side of the live source. Held so [`Self::play`] can read whether
    /// audio is still playing or queued — the input to the per-clip speed
    /// decision — without a round-trip to the audio thread.
    stretch: Mutex<Option<StretchHandle>>,
    /// Live playback speeds as f32 bit patterns. Seeded from `sound` but owned
    /// here so `set_playback_speed` / `set_catch_up_speed` take effect
    /// mid-session; only `play` reads them, and only to stamp the next clip.
    base_speed: AtomicU32,
    catch_up_speed: AtomicU32,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl RodioAudioEngine {
    pub fn new(
        sound: SoundSettings,
        ducking: Arc<dyn AudioDucking>,
        output: OutputPreference,
    ) -> Self {
        Self {
            base_speed: AtomicU32::new(sound.playback_speed.to_bits()),
            catch_up_speed: AtomicU32::new(sound.max_catch_up_speed.to_bits()),
            sound,
            output,
            ducking,
            tx: Mutex::new(None),
            stretch: Mutex::new(None),
            handle: Mutex::new(None),
        }
    }

    /// Lock the command-sender slot. Recovers from poison so a panic in a
    /// previous caller can't brick the engine — the worst case is a torn
    /// state that's already inconsistent.
    fn lock_tx(&self) -> MutexGuard<'_, Option<SyncSender<Command>>> {
        match self.tx.lock() {
            Ok(g) => g,
            Err(poisoned) => {
                tracing::warn!("audio tx mutex poisoned; recovering");
                poisoned.into_inner()
            }
        }
    }

    /// Lock the stretch handle slot. Same poison policy as [`Self::lock_tx`].
    fn lock_stretch(&self) -> MutexGuard<'_, Option<StretchHandle>> {
        match self.stretch.lock() {
            Ok(g) => g,
            Err(poisoned) => {
                tracing::warn!("audio stretch mutex poisoned; recovering");
                poisoned.into_inner()
            }
        }
    }

    /// Speed for the next clip: the base speed when nothing is playing, the
    /// catch-up speed when this clip lands on top of a line that is still
    /// playing or queued. A missing handle (not initialized) reads as idle.
    fn next_clip_speed(&self) -> f32 {
        let during_playback = self
            .lock_stretch()
            .as_ref()
            .is_some_and(|h| h.is_active() || h.total_pending_secs() > 0.0);
        choose_clip_speed(
            during_playback,
            f32::from_bits(self.base_speed.load(Ordering::Relaxed)),
            f32::from_bits(self.catch_up_speed.load(Ordering::Relaxed)),
        )
    }

    /// Lock the join-handle slot. Same poison policy as [`Self::lock_tx`].
    fn lock_handle(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        match self.handle.lock() {
            Ok(g) => g,
            Err(poisoned) => {
                tracing::warn!("audio handle mutex poisoned; recovering");
                poisoned.into_inner()
            }
        }
    }
}

impl fmt::Debug for RodioAudioEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RodioAudioEngine")
            .field("sound", &self.sound)
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl AudioEngine for RodioAudioEngine {
    #[tracing::instrument(skip(self), err)]
    async fn init(&self) -> Result<(), SessionError> {
        let sound = self.sound.clone();
        let ducking = Arc::clone(&self.ducking);
        let output = self.output.clone();
        let (tx, stretch, handle) =
            tokio::task::spawn_blocking(move || spawn_audio_thread(sound, ducking, output))
                .await
                .map_err(|e| SessionError::Audio(format!("audio init task failed: {e}")))??;
        *self.lock_tx() = Some(tx);
        *self.lock_stretch() = Some(stretch);
        *self.lock_handle() = Some(handle);
        Ok(())
    }

    #[tracing::instrument(
        skip(self, clip),
        err,
        fields(clip_id = ?clip.id, clip_bytes = clip.bytes.len())
    )]
    async fn play(&self, clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        let guard = self.lock_tx();
        let Some(tx) = guard.as_ref() else {
            return Err(SessionError::Audio(
                "audio engine is not initialized".to_owned(),
            ));
        };
        // The speed is decided here rather than on the audio thread: the source's
        // playing/queued state lives in atomics on the handle, so reading it is
        // lock-free from either side, and deciding here means `play` can return
        // the chosen speed without waiting on a reply from a thread that is busy
        // decoding.
        let speed = self.next_clip_speed();
        match tx.try_send(Command::Play(clip.bytes, speed)) {
            Ok(()) => Ok(PlaybackInfo { speed }),
            // The audio thread drains the channel every wake, so 256 queued
            // commands means the thread is wedged (e.g. device stall) — losing
            // this clip is unavoidable then. Warn: this should never happen in
            // normal operation.
            Err(mpsc::TrySendError::Full(_)) => {
                tracing::warn!("audio command channel full; audio thread stalled? dropping clip");
                Ok(PlaybackInfo { speed })
            }
            Err(mpsc::TrySendError::Disconnected(_)) => Err(SessionError::Audio(
                "audio thread is not running".to_owned(),
            )),
        }
    }

    async fn set_volume(&self, volume: u8) {
        if let Some(tx) = self.lock_tx().as_ref() {
            let _ = tx.send(Command::SetVolume(volume));
        }
    }

    async fn skip(&self) -> Result<(), SessionError> {
        if let Some(handle) = self.lock_stretch().as_ref() {
            handle.skip();
        }
        Ok(())
    }

    async fn set_ducking(&self, enabled: bool, mute_level: u8) {
        if let Some(tx) = self.lock_tx().as_ref() {
            let _ = tx.send(Command::SetDucking {
                enabled,
                mute_level,
            });
        }
    }

    async fn set_playback_speed(&self, speed: f32) {
        self.base_speed.store(speed.to_bits(), Ordering::Relaxed);
        tracing::debug!(base_speed = speed, "audio base speed changed");
    }

    async fn set_catch_up_speed(&self, speed: f32) {
        self.catch_up_speed
            .store(speed.to_bits(), Ordering::Relaxed);
        tracing::debug!(catch_up_speed = speed, "audio catch-up speed changed");
    }

    #[tracing::instrument(skip(self))]
    async fn shutdown(&self) {
        let tx = self.lock_tx().take();
        let stretch = self.lock_stretch().take();
        drop(stretch);
        let handle = self.lock_handle().take();
        if let Some(tx) = tx {
            let _ = tx.send(Command::Shutdown);
        }
        if let Some(handle) = handle {
            let _ = tokio::task::spawn_blocking(move || handle.join()).await;
        }
        tracing::info!("audio engine shutting down");
    }
}

type SpawnResult = Result<(SyncSender<Command>, StretchHandle, JoinHandle<()>), SessionError>;

fn spawn_audio_thread(
    sound: SoundSettings,
    ducking: Arc<dyn AudioDucking>,
    output: OutputPreference,
) -> SpawnResult {
    let (tx, rx) = mpsc::sync_channel::<Command>(COMMAND_CHANNEL_CAP);
    let (ready_tx, ready_rx) = mpsc::channel::<Result<StretchHandle, String>>();

    let handle = thread::Builder::new()
        .name("gr-audio".to_owned())
        .spawn(move || audio_thread(&rx, &sound, ducking.as_ref(), &ready_tx, output))
        .map_err(|e| {
            tracing::error!(thread = "gr-audio", error = %e, "failed to spawn audio thread");
            SessionError::Audio(format!("failed to spawn audio thread: {e}"))
        })?;

    match ready_rx.recv() {
        Ok(Ok(stretch)) => Ok((tx, stretch, handle)),
        Ok(Err(e)) => {
            let _ = handle.join();
            Err(SessionError::Audio(e))
        }
        Err(_) => {
            let _ = handle.join();
            Err(SessionError::Audio(
                "audio thread exited during init".to_owned(),
            ))
        }
    }
}
