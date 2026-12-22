//! Deletes log and crash files older than the retention window.

use std::path::Path;
use std::time::{Duration, SystemTime};

/// Removes `gamereader.log.*` and `crash-*.log` files in `log_dir` whose mtime
/// is older than `retention_days`. Best-effort: any IO error on a single entry
/// is skipped so a transient failure never blocks startup.
pub(crate) fn sweep_old_logs(log_dir: &Path, retention_days: u16) {
    let max_age = Duration::from_secs(u64::from(retention_days) * 24 * 60 * 60);
    let now = SystemTime::now();

    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !is_managed_log_file(&path) {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if now.duration_since(modified).is_ok_and(|age| age > max_age) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Removes stale per-session entries under `<sessions_dir>/*` whose mtime is
/// older than `retention_days`. Sessions are logged as flat
/// `session-<uuid>.log.jsonl` files (see `SessionLogs::register`); a
/// UUID-named directory is also accepted for forward compatibility with a
/// future nested layout. Anything else (a name that is neither a bare UUID
/// nor a `session-<uuid>.log.jsonl` file) is left untouched. Best-effort: IO
/// errors are skipped.
pub(crate) fn sweep_old_session_dirs(sessions_dir: &Path, retention_days: u16) {
    let max_age = Duration::from_secs(u64::from(retention_days) * 24 * 60 * 60);
    let now = SystemTime::now();

    let Ok(entries) = std::fs::read_dir(sessions_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        let is_stale_target = if path.is_dir() {
            uuid::Uuid::parse_str(name).is_ok()
        } else {
            session_log_file_id(name).is_some()
        };
        if !is_stale_target {
            continue;
        }

        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if now.duration_since(modified).is_ok_and(|age| age > max_age) {
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// Parses the session id out of a flat `session-<uuid>.log.jsonl` file name,
/// as written by `SessionLogs::register`.
fn session_log_file_id(name: &str) -> Option<uuid::Uuid> {
    let id = name.strip_prefix("session-")?.strip_suffix(".log.jsonl")?;
    uuid::Uuid::parse_str(id).ok()
}

/// Whether `path` is a log file this crate is responsible for pruning.
fn is_managed_log_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.starts_with("gamereader.log") || (name.starts_with("crash-") && name.ends_with(".log"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

    fn write_file(dir: &Path, name: &str, age: Duration) {
        let path = dir.join(name);
        let mut f = File::create(&path).unwrap();
        f.write_all(b"x").unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    fn write_dir(dir: &Path, name: &str, age: Duration) {
        let path = dir.join(name);
        std::fs::create_dir_all(&path).unwrap();
        let f = File::create(path.join("session.log.jsonl")).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
        // The sweep checks the parent directory's mtime, not the log file's,
        // so backdate the folder too. `File::set_modified` does not work on
        // directories, so we use the `filetime` crate directly.
        let ft = filetime::FileTime::from_system_time(SystemTime::now() - age);
        let _ = filetime::set_file_mtime(&path, ft);
    }

    /// The real on-disk shape written by `SessionLogs::register` — a flat
    /// `session-<uuid>.log.jsonl` file directly under the sessions dir.
    fn write_flat_session_log(dir: &Path, session_id: uuid::Uuid, age: Duration) {
        write_file(dir, &format!("session-{session_id}.log.jsonl"), age);
    }

    #[test]
    fn deletes_only_stale_managed_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let old = Duration::from_secs(15 * 24 * 60 * 60);
        let fresh = Duration::from_secs(60);

        write_file(p, "gamereader.log.2026-06-01", old);
        write_file(p, "crash-20260601-101010.log", old);
        write_file(p, "gamereader.log.2026-06-22", fresh);
        write_file(p, "unrelated.txt", old);

        sweep_old_logs(p, 14);

        assert!(!p.join("gamereader.log.2026-06-01").exists());
        assert!(!p.join("crash-20260601-101010.log").exists());
        assert!(p.join("gamereader.log.2026-06-22").exists());
        assert!(p.join("unrelated.txt").exists());
    }

    #[test]
    fn deletes_stale_flat_session_logs() {
        // The layout `SessionLogs::register` actually produces: flat
        // `session-<uuid>.log.jsonl` files directly under the sessions dir.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let old = Duration::from_secs(15 * 24 * 60 * 60);
        let fresh = Duration::from_secs(60);

        let stale_id = uuid::Uuid::new_v4();
        let fresh_id = uuid::Uuid::new_v4();
        write_flat_session_log(p, stale_id, old);
        write_flat_session_log(p, fresh_id, fresh);
        write_file(p, "not-a-session-log.jsonl", old);

        sweep_old_session_dirs(p, 14);

        assert!(!p.join(format!("session-{stale_id}.log.jsonl")).exists());
        assert!(p.join(format!("session-{fresh_id}.log.jsonl")).exists());
        assert!(p.join("not-a-session-log.jsonl").exists());
    }

    #[test]
    fn deletes_stale_session_folders() {
        // Also accepted for forward compatibility with a nested layout.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let old = Duration::from_secs(15 * 24 * 60 * 60);
        let fresh = Duration::from_secs(60);

        let stale_id = uuid::Uuid::new_v4();
        let fresh_id = uuid::Uuid::new_v4();
        write_dir(p, &stale_id.to_string(), old);
        write_dir(p, &fresh_id.to_string(), fresh);
        write_dir(p, "not-a-uuid", old);

        sweep_old_session_dirs(p, 14);

        assert!(!p.join(stale_id.to_string()).exists());
        assert!(p.join(fresh_id.to_string()).exists());
        assert!(p.join("not-a-uuid").exists());
    }

    #[test]
    fn missing_dir_is_noop() {
        sweep_old_logs(Path::new("definitely-does-not-exist-xyz"), 14);
        sweep_old_session_dirs(Path::new("definitely-does-not-exist-xyz"), 14);
    }
}
