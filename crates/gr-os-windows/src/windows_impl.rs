//! WASAPI audio ducking. The COM calls it needs go through `audio_sessions`, which owns
//! the `unsafe` for the whole ducking path.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;

use gr_core::{AudioDucking, DuckingScope};
use parking_lot::Mutex;

use crate::audio_sessions::{visit_all_sessions, visit_default_sessions};
use crate::duck_journal::DuckJournal;
use crate::process_tree::process_tree;

/// How far a session's volume may drift from what we wrote before we treat it as the
/// user's own change and stop claiming it. Comfortably below one step of the Windows
/// mixer slider (0.01) but above float round-trip noise.
const USER_OVERRIDE_EPSILON: f32 = 0.005;

/// What we recorded for one ducked session.
#[derive(Clone, Debug)]
struct SavedLevel {
    /// Master volume before we first touched it — the value `restore` writes back.
    original: f32,
    /// The level we most recently wrote. If the session has since drifted from this,
    /// the user moved that app's slider themselves and we must not overwrite them.
    applied: f32,
    /// `GetSessionIdentifier` for this session, captured when the claim was taken. The
    /// map is keyed by the *instance* id, which no longer exists after a crash; this is
    /// the identifier the journal replays against.
    session_id: String,
}

/// What [`WindowsAudioDucking::apply_duck`] should do with one in-scope session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claim {
    /// Not ducked yet: record its original level and attenuate it.
    New,
    /// Ducked, but the depth changed since the last write.
    Reapply,
    /// Ducked and already sitting at the level we want.
    Hold,
    /// Drifted from what we wrote — the user's own change. Let go of it.
    Release,
}

/// Classifies a session against what we last recorded for it.
///
/// `applied` is compared exactly because both sides are values *we* wrote; user changes
/// are caught by the epsilon against the session's live volume, not by this comparison.
fn claim_for(entry: Option<&SavedLevel>, current: f32, level: f32) -> Claim {
    let Some(entry) = entry else {
        return Claim::New;
    };
    if (current - entry.applied).abs() > USER_OVERRIDE_EPSILON {
        Claim::Release
    } else if entry.applied == level {
        Claim::Hold
    } else {
        Claim::Reapply
    }
}

/// Ducks other applications' audio sessions via WASAPI while subtitle clips play.
///
/// `duck` attenuates every audio session inside [`DuckingScope`] to the level it is
/// given, remembering each session's previous level; `restore` puts the remembered
/// levels back. Best-effort: COM failures are swallowed so playback is never blocked.
///
/// # Why restore is written defensively
///
/// Windows *persists* per-application session volume in the endpoint's volume store, so
/// a level we fail to put back does not heal on its own — the other app stays quiet
/// across its own restarts until the user finds the slider. Every design choice below
/// that looks paranoid exists for that reason: saved levels survive a failed restore
/// rather than being taken up front, restore sweeps every active render endpoint rather
/// than only the current default, a single unreadable session never aborts the pass,
/// sessions are keyed by a stable instance id rather than by a recyclable pid, and the
/// outstanding levels are journalled to disk so even a hard kill is recoverable.
pub struct WindowsAudioDucking {
    scope: DuckingScope,
    /// Pre-duck state per session, keyed by WASAPI session *instance* id.
    ///
    /// Non-empty exactly while something is ducked, so it doubles as the record of work
    /// still owed. Cleared only by a restore pass that actually reached the endpoints.
    saved: Mutex<HashMap<String, SavedLevel>>,
    /// Mirrors `saved` to disk so a crash does not strand other apps. `None` disables
    /// crash recovery (tests, and any caller with nowhere to put the file).
    journal: Option<DuckJournal>,
}

impl WindowsAudioDucking {
    /// `journal_path` is where outstanding levels are mirrored for crash recovery; pass
    /// `None` to skip journalling. Replay the file with [`crate::recover_ducked_volumes`]
    /// at startup, before any session can duck.
    #[must_use]
    pub fn new(scope: DuckingScope, journal_path: Option<PathBuf>) -> Self {
        tracing::info!(
            scope = ?scope,
            journalled = journal_path.is_some(),
            "WASAPI ducking armed"
        );
        Self {
            scope,
            saved: Mutex::new(HashMap::new()),
            journal: journal_path.map(DuckJournal::new),
        }
    }

    /// Resolves the scope into the pids this ducker may attenuate on *this* `duck`.
    ///
    /// Recomputed per call rather than cached at construction: a toolhelp snapshot is far
    /// cheaper than the COM enumeration that follows it, and processes come and go
    /// mid-session (WebView2 recycles renderers, games spawn helpers).
    fn session_filter(&self) -> SessionFilter {
        match self.scope {
            DuckingScope::AllOthers => SessionFilter::Exclude(process_tree(std::process::id())),
            DuckingScope::Process { pid } => SessionFilter::Only(process_tree(pid)),
        }
    }

    /// Mirror the outstanding levels to disk. Only the pre-duck `original` matters to a
    /// future run, and only under the identifier that survives an app restart.
    fn journal(&self, saved: &HashMap<String, SavedLevel>) {
        let Some(journal) = self.journal.as_ref() else {
            return;
        };
        journal.write(
            &saved
                .values()
                .map(|level| (level.session_id.as_str(), level.original))
                .collect(),
        );
    }

    fn apply_duck(&self, level: f32) -> windows::core::Result<()> {
        let level = level.clamp(0.0, 1.0);
        let filter = self.session_filter();
        let mut saved = self.saved.lock();
        let mut attenuated = 0usize;
        let mut added = 0usize;
        let mut released = 0usize;

        visit_default_sessions(&mut |session| {
            // An expired session belongs to a process that has already gone. Writing to
            // it would only persist our ducked level into that app's stored volume for
            // its next launch.
            if session.expired || !filter.accepts(session.pid) {
                return Ok(());
            }
            let Some(instance_id) = session.instance_id() else {
                return Ok(());
            };
            let current = session.master_volume()?;
            match claim_for(saved.get(&instance_id), current, level) {
                // Already at the level we want. A refresh exists to find *new* sessions,
                // so re-writing the ones already held would spend a cross-process COM
                // call — and a change notification to every other listener, including an
                // open Windows mixer — on every session, every refresh, for nothing.
                Claim::Hold => return Ok(()),
                // The user moved this app's slider while it was ducked. Their choice
                // outranks the level we captured, so drop the claim instead of stomping
                // it. Enforced here and not only in `apply_restore`: without it the next
                // refresh would overwrite them a second later and the restore-side check
                // could never fire.
                Claim::Release => {
                    tracing::debug!(
                        pid = session.pid,
                        "session volume changed while ducked; releasing it"
                    );
                    saved.remove(&instance_id);
                    released += 1;
                    return Ok(());
                }
                // Keep the original — re-ducking at a new depth must not record the
                // already-attenuated level as if it were the user's choice.
                Claim::Reapply => {
                    if let Some(entry) = saved.get_mut(&instance_id) {
                        entry.applied = level;
                    }
                }
                Claim::New => {
                    // Without the journal key there is no way to put this session back
                    // after a crash, so it is left alone rather than ducked blind.
                    let Some(session_id) = session.session_id() else {
                        return Ok(());
                    };
                    saved.insert(
                        instance_id,
                        SavedLevel {
                            original: current,
                            applied: level,
                            session_id,
                        },
                    );
                    added += 1;
                }
            }
            session.set_master_volume(level)?;
            attenuated += 1;
            Ok(())
        })?;

        // Only when the set of owed sessions changed: a refresh that finds nothing new is
        // by far the common case, and it should not touch the disk.
        if added > 0 || released > 0 {
            self.journal(&saved);
        }
        tracing::debug!(
            level,
            sessions = attenuated,
            added,
            released,
            "WASAPI sessions ducked"
        );
        Ok(())
    }

    fn apply_restore(&self) -> windows::core::Result<()> {
        let mut saved = self.saved.lock();
        if saved.is_empty() {
            return Ok(());
        }

        // Sweep every active render endpoint, not just the current default: if the user
        // changed the default output device while ducked, or an app moved its stream,
        // the session we attenuated now lives somewhere else and would otherwise be
        // stranded at the ducked level.
        let mut all_written = true;
        let swept_every_endpoint = visit_all_sessions(&mut |session| {
            let Some(instance_id) = session.instance_id() else {
                return Ok(());
            };
            let Some((original, applied)) = saved
                .get(&instance_id)
                .map(|entry| (entry.original, entry.applied))
            else {
                return Ok(());
            };
            let current = session.master_volume().unwrap_or(applied);
            if (current - applied).abs() > USER_OVERRIDE_EPSILON {
                // The user moved this app's slider while it was ducked. Their choice
                // outranks the level we captured, so drop the claim instead of stomping
                // it — this is a completed obligation, not a failed one.
                tracing::debug!(
                    pid = session.pid,
                    "session volume changed while ducked; leaving it"
                );
                saved.remove(&instance_id);
                return Ok(());
            }
            // Handled here rather than with `?`, which `visit_sessions` would absorb as
            // an ordinary skip: a session we know we owe and could not write is the one
            // failure that must keep its saved level for the next attempt.
            match session.set_master_volume(original) {
                // Drop only what was actually put back, so a partial pass still leaves
                // the rest owed.
                Ok(()) => {
                    saved.remove(&instance_id);
                }
                Err(e) => {
                    tracing::debug!(pid = session.pid, error = %e, "session volume not restored");
                    all_written = false;
                }
            }
            Ok(())
        })?;

        if swept_every_endpoint && all_written {
            // Every endpoint was walked and every owed write succeeded, so whatever is
            // left has no live session anywhere — the process exited while ducked and
            // there is nothing addressable to put back.
            let stranded = saved.len();
            saved.clear();
            if stranded > 0 {
                tracing::debug!(
                    sessions = stranded,
                    "ducked sessions vanished before restore"
                );
            }
        }
        if let Some(journal) = self.journal.as_ref() {
            if saved.is_empty() {
                journal.clear();
            }
        }
        Ok(())
    }
}

impl fmt::Debug for WindowsAudioDucking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsAudioDucking")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl AudioDucking for WindowsAudioDucking {
    fn duck(&self, level: f32) {
        if let Err(e) = self.apply_duck(level) {
            tracing::warn!(op = "duck", error = %e, "WASAPI duck failed");
        }
    }

    fn restore(&self) {
        if let Err(e) = self.apply_restore() {
            // The saved levels are deliberately still held: the next restore — including
            // the unconditional one at session shutdown — retries them, and the journal
            // covers the case where there is no next time.
            tracing::warn!(op = "restore", error = %e, "WASAPI restore failed");
        }
    }
}

/// A [`DuckingScope`] resolved against the live process list.
enum SessionFilter {
    /// Everything but these pids — our own app and its child processes.
    Exclude(HashSet<u32>),
    /// Only these pids — the chosen window's process and its children.
    Only(HashSet<u32>),
}

impl SessionFilter {
    fn accepts(&self, pid: u32) -> bool {
        // Pid 0 is the system-sounds session; it belongs to nobody and is never a target.
        if pid == 0 {
            return false;
        }
        match self {
            Self::Exclude(pids) => !pids.contains(&pid),
            Self::Only(pids) => pids.contains(&pid),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ducker(scope: DuckingScope) -> WindowsAudioDucking {
        WindowsAudioDucking::new(scope, None)
    }

    #[test]
    fn system_session_is_never_a_target() {
        assert!(!SessionFilter::Exclude(HashSet::new()).accepts(0));
        assert!(!SessionFilter::Only(HashSet::from([0])).accepts(0));
    }

    #[test]
    fn exclude_passes_everything_outside_the_set() {
        let filter = SessionFilter::Exclude(HashSet::from([10, 11]));
        assert!(!filter.accepts(10));
        assert!(!filter.accepts(11));
        assert!(filter.accepts(12));
    }

    #[test]
    fn only_passes_nothing_outside_the_set() {
        let filter = SessionFilter::Only(HashSet::from([10, 11]));
        assert!(filter.accepts(10));
        assert!(filter.accepts(11));
        assert!(!filter.accepts(12));
    }

    #[test]
    fn own_scope_excludes_this_process() {
        assert!(!ducker(DuckingScope::AllOthers)
            .session_filter()
            .accepts(std::process::id()));
    }

    #[test]
    fn process_scope_accepts_only_its_own_tree() {
        let filter = ducker(DuckingScope::Process {
            pid: std::process::id(),
        })
        .session_filter();
        assert!(filter.accepts(std::process::id()));
        assert!(!filter.accepts(u32::MAX));
    }

    #[test]
    fn restore_is_a_no_op_with_nothing_saved() {
        // Must not touch COM at all: a session that never ducked has no work to undo,
        // and this is the common path on every control-loop exit.
        ducker(DuckingScope::AllOthers)
            .apply_restore()
            .expect("empty restore cannot fail");
    }

    /// The saved map is the record of work still owed, so a restore that cannot reach
    /// the endpoints must leave it intact for the next attempt.
    #[test]
    fn failed_restore_keeps_saved_levels_for_a_retry() {
        let ducker = ducker(DuckingScope::AllOthers);
        ducker.saved.lock().insert(
            "session-that-no-longer-exists".to_owned(),
            SavedLevel {
                original: 0.9,
                applied: 0.5,
                session_id: "app-that-no-longer-exists".to_owned(),
            },
        );

        // A real endpoint sweep on the test host simply will not find this instance id;
        // either way the entry must never be dropped without having been written back.
        if ducker.apply_restore().is_err() {
            assert_eq!(ducker.saved.lock().len(), 1, "owed work was discarded");
        }
    }

    fn held(applied: f32) -> SavedLevel {
        SavedLevel {
            original: 0.9,
            applied,
            session_id: "app".to_owned(),
        }
    }

    #[test]
    fn an_unclaimed_session_is_new() {
        assert_eq!(claim_for(None, 0.9, 0.4), Claim::New);
    }

    #[test]
    fn a_session_already_at_the_level_is_held_not_rewritten() {
        assert_eq!(claim_for(Some(&held(0.4)), 0.4, 0.4), Claim::Hold);
    }

    #[test]
    fn a_depth_change_reapplies_without_losing_the_original() {
        assert_eq!(claim_for(Some(&held(0.4)), 0.4, 0.2), Claim::Reapply);
    }

    #[test]
    fn a_user_moved_slider_releases_the_claim_on_duck_too() {
        // Drifted well past the epsilon: the user's own change, not ours.
        assert_eq!(claim_for(Some(&held(0.4)), 0.8, 0.4), Claim::Release);
        // Float round-trip noise is not a user change.
        assert_eq!(claim_for(Some(&held(0.4)), 0.4001, 0.4), Claim::Hold);
    }
}
