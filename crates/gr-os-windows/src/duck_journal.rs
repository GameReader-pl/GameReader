//! Crash-recovery journal for ducked volumes.
//!
//! Windows persists per-application session volume in the endpoint's volume store, so a
//! level we lower and never put back does not heal on its own — the other application
//! stays quiet across its own restarts until the user finds the slider. An orderly
//! shutdown always restores, but a hard kill (Task Manager, a crash, a power loss) has
//! no chance to.
//!
//! So the levels we owe are also written to a small file. On the next launch,
//! [`recover`] replays whatever is still there and deletes it. The journal is keyed by
//! `GetSessionIdentifier` rather than the instance id used in memory: by the time we run
//! again, the affected application has very likely restarted with a fresh session
//! instance, and only the per-application identifier still matches.
//!
//! Every operation is best-effort. A journal that cannot be written must never stop a
//! session from starting, and a journal that cannot be read is discarded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::audio_sessions::visit_all_sessions;

/// Pre-duck volumes keyed by `GetSessionIdentifier`.
type Entries = HashMap<String, f32>;

/// Writes the volumes a ducker currently owes to disk, so a hard kill is recoverable.
pub(crate) struct DuckJournal {
    path: PathBuf,
}

impl DuckJournal {
    /// The parent directory is created once here rather than on every write: it cannot
    /// come and go over a session's lifetime, and `write` sits on the audio control
    /// thread at the start of every speech burst.
    pub(crate) fn new(path: PathBuf) -> Self {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        Self { path }
    }

    /// Records the outstanding levels, replacing any previous content.
    pub(crate) fn write(&self, entries: &HashMap<&str, f32>) {
        if entries.is_empty() {
            self.clear();
            return;
        }
        let Ok(body) = serde_json::to_string(entries) else {
            return;
        };
        if let Err(e) = std::fs::write(&self.path, body) {
            tracing::warn!(path = %self.path.display(), error = %e, "could not write duck journal");
        }
    }

    /// Drops the journal — nothing is owed any more.
    pub(crate) fn clear(&self) {
        remove(&self.path);
    }
}

/// Replays a journal left behind by a previous run, then deletes it.
///
/// Call once at startup, before any session can duck. Silently does nothing when there
/// is no journal, which is the overwhelmingly common case.
pub fn recover(path: &Path) {
    let Some(mut owed) = read(path) else {
        return;
    };
    tracing::info!(
        sessions = owed.len(),
        "restoring volumes ducked by a previous run"
    );

    let swept = visit_all_sessions(&mut |session| {
        let Some(session_id) = session.session_id() else {
            return Ok(());
        };
        let Some(level) = owed.get(&session_id).copied() else {
            return Ok(());
        };
        session.set_master_volume(level)?;
        owed.remove(&session_id);
        Ok(())
    });

    match swept {
        // Anything still owed has no live session on any endpoint. That application has
        // not been launched since the crash; when it is, Windows restores its persisted
        // (ducked) level and nothing here can reach it. Dropping the journal is still
        // right — carrying it forever would restore a stale level over whatever the user
        // has since chosen.
        Ok(true) => {
            if !owed.is_empty() {
                tracing::warn!(
                    sessions = owed.len(),
                    "some volumes ducked by a previous run could not be reached"
                );
            }
            remove(path);
        }
        // Endpoints were unreachable: keep the journal and try again next launch.
        Ok(false) => tracing::warn!("duck journal recovery incomplete; keeping it for next launch"),
        Err(e) => tracing::warn!(error = %e, "duck journal recovery failed"),
    }
}

fn read(path: &Path) -> Option<Entries> {
    let body = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Entries>(&body) {
        Ok(entries) if !entries.is_empty() => Some(entries),
        Ok(_) => {
            remove(path);
            None
        }
        Err(e) => {
            tracing::warn!(error = %e, "discarding unreadable duck journal");
            remove(path);
            None
        }
    }
}

fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(path = %path.display(), error = %e, "could not remove duck journal");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "gr-duck-journal-{name}-{}.json",
            std::process::id()
        ))
    }

    #[test]
    fn write_then_read_round_trips() {
        let path = temp_path("roundtrip");
        let journal = DuckJournal::new(path.clone());
        let id = String::from("session-a\\example👋");
        let entries = HashMap::from([(id.as_str(), 0.75)]);

        journal.write(&entries);
        drop(id);
        assert_eq!(
            read(&path),
            Some(Entries::from([("session-a\\example👋".to_owned(), 0.75)]))
        );

        journal.clear();
        assert!(read(&path).is_none());
    }

    #[test]
    fn writing_nothing_owed_clears_the_journal() {
        let path = temp_path("empty");
        let journal = DuckJournal::new(path.clone());

        journal.write(&HashMap::from([("session-a", 0.5)]));
        journal.write(&HashMap::new());

        assert!(!path.exists(), "an empty journal must not linger");
    }

    #[test]
    fn a_corrupt_journal_is_discarded_not_replayed() {
        let path = temp_path("corrupt");
        std::fs::write(&path, "{not json").expect("seed corrupt journal");

        assert!(read(&path).is_none());
        assert!(!path.exists(), "corrupt journal must be removed");
    }

    #[test]
    fn clearing_a_missing_journal_is_not_an_error() {
        DuckJournal::new(temp_path("absent")).clear();
    }
}
