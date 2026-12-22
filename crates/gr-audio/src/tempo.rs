//! Per-clip tempo chooser.
//!
//! Pure: no I/O, no audio thread, no time source. [`choose_clip_speed`] is
//! unit-tested directly without an audio device.
//!
//! Each subtitle clip carries its own playback speed. The first clip of a burst
//! plays at the user's base `playback_speed`; every follow-up clip that arrives
//! while audio is still active or queued plays at `max_catch_up_speed` instead.
//! There is no continuous adaptive smoothing inside a clip.

/// Decide the tempo for a newly arriving clip.
///
/// * `during_playback` is `true` when another clip is currently playing or when
///   at least one clip is already queued behind it. That is the signal that the
///   next line is a follow-up triggered by a dialogue change.
/// * Base speed is the user's chosen `playback_speed` (default 1.0).
/// * Catch-up speed is `max_catch_up_speed` (default 1.2), clamped to never be
///   slower than base.
pub(crate) fn choose_clip_speed(
    during_playback: bool,
    base_speed: f32,
    max_catch_up_speed: f32,
) -> f32 {
    let max = max_catch_up_speed.max(base_speed);
    if during_playback {
        max
    } else {
        base_speed
    }
}

#[cfg(test)]
mod tests {
    use super::choose_clip_speed;

    #[test]
    fn first_clip_uses_base_speed() {
        assert!((choose_clip_speed(false, 1.0, 1.2) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn follow_up_clip_uses_catch_up_speed() {
        assert!((choose_clip_speed(true, 1.0, 1.2) - 1.2).abs() < 1e-6);
    }

    #[test]
    fn catch_up_is_never_slower_than_base() {
        assert!((choose_clip_speed(true, 1.4, 1.0) - 1.4).abs() < 1e-6);
    }
}
