use gr_core::AudioDucking;

/// An [`AudioDucking`] that does nothing — used when the platform has no ducking
/// implementation, or when the session's scope could not be resolved.
///
/// *Not* used when ducking is switched off in settings: the gate is live, so a real
/// ducker is armed for every session and the control loop simply never asks it to duck.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopAudioDucking;

impl AudioDucking for NoopAudioDucking {
    fn duck(&self, _level: f32) {}

    fn restore(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duck_and_restore_are_no_ops() {
        let ducker = NoopAudioDucking;
        ducker.duck(0.5);
        ducker.restore();
    }
}
