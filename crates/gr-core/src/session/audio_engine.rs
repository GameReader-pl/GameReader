use async_trait::async_trait;

use crate::session::{AudioClip, SessionError};

/// Playback metadata returned by [`AudioEngine::play`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackInfo {
    /// The per-clip speed the engine will use for this clip.
    pub speed: f32,
}

/// Plays subtitle audio clips through an output device. Ignorant of voice packs and
/// subtitles — it only receives encoded clips and a playback policy.
#[async_trait]
pub trait AudioEngine: Send + Sync {
    /// Prepares the output device and playback queue.
    async fn init(&self) -> Result<(), SessionError>;

    /// Enqueues a clip for sequential playback and returns the speed that will be
    /// used for it so the session log can show it.
    async fn play(&self, clip: AudioClip) -> Result<PlaybackInfo, SessionError>;

    /// Stops only the current clip and immediately advances the playback queue.
    /// An idle engine must do nothing; queued clips and playback history survive.
    async fn skip(&self) -> Result<(), SessionError>;

    /// Sets the master volume in `[0, 200]`. Implementations may ignore the
    /// call when they don't support live volume updates (default no-op).
    async fn set_volume(&self, _volume: u8) {}

    /// Updates the ducking gate and depth mid-session, so a settings change takes
    /// effect without restarting the session. `mute_level` is the attenuation
    /// percentage from `SoundSettings`. Default no-op.
    async fn set_ducking(&self, _enabled: bool, _mute_level: u8) {}

    /// Updates the base playback speed mid-session (`0.8..=1.8`), so changing the
    /// setting takes effect without restarting. Implementations may ignore the
    /// call when they don't support live speed updates (default no-op).
    async fn set_playback_speed(&self, _speed: f32) {}

    /// Updates the catch-up playback speed mid-session (`0.8..=1.8`), used for
    /// follow-up clips triggered while another clip is playing. Implementations
    /// may ignore the call when they don't support live speed updates.
    async fn set_catch_up_speed(&self, _speed: f32) {}

    /// Stops playback and releases the device.
    async fn shutdown(&self);
}
