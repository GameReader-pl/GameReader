/// Which processes' audio a ducker attenuates.
///
/// Derived per session from the chosen capture target — capturing a whole display
/// means "everything but us", while capturing a single window (OCR) or injecting into
/// a game (HOOK) means "only that process". Session-scoped and never persisted, so it
/// is neither a settings field nor part of the IPC surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuckingScope {
    /// Every process on the default render endpoint except this app and its children.
    AllOthers,
    /// Only `pid` and its descendants — games that render audio from a helper process
    /// are ducked along with their main process.
    Process {
        /// Root of the process tree to attenuate.
        pid: u32,
    },
}

/// Lowers other applications' audio while subtitle clips play, restoring it when the
/// queue drains. Implemented per OS (see `gr-os-windows`).
///
/// Methods are synchronous: OS audio-session APIs are blocking, and the audio engine
/// drives ducking from its own dedicated playback thread.
pub trait AudioDucking: Send + Sync {
    /// Engage ducking, holding every process in scope at `level` — `0.0` silences
    /// them, `1.0` leaves them alone. See [`crate::SoundSettings::duck_level`].
    ///
    /// May be called again while already ducked, with a different `level`, when the
    /// user moves the depth slider mid-session. Implementations must therefore keep
    /// their record of pre-duck volumes across repeated calls: only the first duck
    /// of a session sees the true original level.
    fn duck(&self, level: f32);

    /// Restore other apps' audio to its pre-duck level.
    fn restore(&self);
}
