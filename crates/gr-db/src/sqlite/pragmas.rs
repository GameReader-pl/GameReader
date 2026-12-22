//! Connection settings shared by the disk and in-memory workers.
//!
//! Disk databases must report WAL; we do not silently accept a rollback
//! journal on a filesystem where WAL is unavailable. `synchronous=FULL` is the
//! user-state durability choice from the VUX-34 scope, and a 5000 ms busy
//! timeout covers a short competing reader such as a backup tool.

use std::time::Duration;

use rusqlite::Connection;

use crate::error::DbError;

pub(crate) const BUSY_TIMEOUT_MS: i64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PragmaReport {
    pub journal_mode: String,
    pub synchronous: i64,
    pub busy_timeout_ms: i64,
    pub foreign_keys: bool,
    pub wal_autocheckpoint: i64,
}

pub(crate) fn configure(conn: &Connection, in_memory: bool) -> Result<PragmaReport, DbError> {
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS as u64))?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;\
         PRAGMA synchronous = FULL;\
         PRAGMA wal_autocheckpoint = 1000;",
    )?;

    let journal_mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if !in_memory && !journal_mode.eq_ignore_ascii_case("wal") {
        return Err(DbError::WalUnavailable { mode: journal_mode });
    }

    let synchronous: i64 = conn.query_row("PRAGMA synchronous", [], |row| row.get(0))?;
    if synchronous != 2 {
        return Err(DbError::Schema(format!(
            "SQLite synchronous did not stay FULL (reported {synchronous})"
        )));
    }
    let busy_timeout_ms: i64 = conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
    if busy_timeout_ms != BUSY_TIMEOUT_MS {
        return Err(DbError::Schema(format!(
            "SQLite busy_timeout did not stay {BUSY_TIMEOUT_MS} ms (reported {busy_timeout_ms})"
        )));
    }
    let foreign_keys: i64 = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if foreign_keys != 1 {
        return Err(DbError::Schema(
            "SQLite foreign_keys could not be enabled".to_owned(),
        ));
    }
    let wal_autocheckpoint: i64 =
        conn.query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))?;
    if wal_autocheckpoint != 1000 {
        return Err(DbError::Schema(format!(
            "SQLite wal_autocheckpoint did not stay 1000 (reported {wal_autocheckpoint})"
        )));
    }

    Ok(PragmaReport {
        journal_mode,
        synchronous,
        busy_timeout_ms,
        foreign_keys: foreign_keys == 1,
        wal_autocheckpoint,
    })
}

/// Explicit WAL checkpoint before an explicit close.
///
/// `PRAGMA wal_checkpoint(TRUNCATE)` returns exactly one row
/// `(busy, log_frames, checkpointed_frames)`. The row must be stepped: the
/// `Rows` iterator is lazy, so dropping it without calling `next()` would
/// neither run the checkpoint nor surface prepare/step errors. A busy result
/// means another connection still holds a WAL snapshot and the truncation did
/// not complete; callers must report that instead of assuming success. The
/// connection still closes afterwards and the next open recovers from the
/// untruncated WAL.
pub(crate) fn checkpoint(conn: &Connection) -> Result<(), DbError> {
    let mut statement = conn.prepare("PRAGMA wal_checkpoint(TRUNCATE)")?;
    let mut rows = statement.query([])?;
    let Some(row) = rows.next()? else {
        // In-memory (and other non-WAL) databases return no row; there is no
        // WAL to checkpoint.
        return Ok(());
    };
    let busy: i64 = row.get(0)?;
    let log_frames: i64 = row.get(1)?;
    let checkpointed_frames: i64 = row.get(2)?;
    if busy != 0 {
        return Err(DbError::Checkpoint {
            message: format!(
                "TRUNCATE checkpoint could not complete because another connection is using \
                 the WAL (busy; {log_frames} WAL frames, {checkpointed_frames} checkpointed)"
            ),
        });
    }
    Ok(())
}
