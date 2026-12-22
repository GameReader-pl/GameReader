//! The session transcript: what the user's game said and what was played,
//! written into the per-session log for the session page to show.
//!
//! Transcript events are `INFO` on [`TRANSCRIPT_TARGET`] so they reach the
//! session file even in a release build with developer mode off, and they are
//! filtered out of the global daily log, which keeps its "lifecycle only"
//! `INFO` policy — one line per subtitle there would be per-item noise.

/// `tracing` target of transcript events.
pub const TRANSCRIPT_TARGET: &str = "gr_transcript";

/// Whether an event belongs in the global daily log file.
pub(crate) fn is_global_log_event(target: &str) -> bool {
    target != TRANSCRIPT_TARGET
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_events_stay_out_of_the_global_log() {
        assert!(!is_global_log_event(TRANSCRIPT_TARGET));
        assert!(is_global_log_event("gr_session::game_session"));
        assert!(is_global_log_event("gr_transcript_extra"));
    }
}
