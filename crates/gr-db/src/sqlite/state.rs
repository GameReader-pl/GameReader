//! Explicit SQLite initialization/reset state.
//!
//! A SQLite file's existence is not proof that initialization finished. The
//! single `db_state` row records either an initialized database or a reset
//! whose intent was committed before the first legacy-store removal. A crash
//! anywhere after that point resumes deletion on the next open; a completed
//! database is never reset just because old SurrealKV files reappear.

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::error::DbError;
use crate::util::now_rfc3339;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DbState {
    ResetPending,
    Initialized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StateRow {
    pub(crate) state: DbState,
    /// Entry names recorded before the first removal. Empty for an
    /// initialized database and for a reset that was interrupted before it
    /// could record any entry (the next open re-detects).
    pub(crate) reset_targets: Vec<String>,
}

pub(crate) fn read_state(conn: &Connection) -> Result<Option<StateRow>, DbError> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT state, reset_targets FROM db_state WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((state, targets)) = row else {
        return Ok(None);
    };
    let state = match state.as_str() {
        "reset_pending" => DbState::ResetPending,
        "initialized" => DbState::Initialized,
        other => {
            return Err(DbError::InvalidState(format!(
                "unknown db_state value {other:?}"
            )));
        }
    };
    let reset_targets = match targets {
        None => Vec::new(),
        Some(raw) if raw.trim().is_empty() => Vec::new(),
        Some(raw) => serde_json::from_str::<Vec<String>>(&raw).map_err(|error| {
            DbError::InvalidState(format!("reset_targets is not a string array: {error}"))
        })?,
    };
    Ok(Some(StateRow {
        state,
        reset_targets,
    }))
}

/// Commits the durable intent before the first deletion. The caller must not
/// remove anything until this transaction has committed.
pub(crate) fn write_reset_pending(tx: &Transaction<'_>, targets: &[&str]) -> Result<(), DbError> {
    let targets = serde_json::to_string(targets)
        .map_err(|error| DbError::Serialize(format!("reset targets: {error}")))?;
    tx.execute(
        "INSERT INTO db_state (id, state, reset_targets, updated_at) \
         VALUES (1, 'reset_pending', ?1, ?2) \
         ON CONFLICT(id) DO UPDATE SET \
            state = excluded.state, \
            reset_targets = excluded.reset_targets, \
            updated_at = excluded.updated_at",
        params![targets, now_rfc3339()],
    )?;
    Ok(())
}

/// Commits the initialized marker after every removal and seed step succeeded.
pub(crate) fn write_initialized(tx: &Transaction<'_>) -> Result<(), DbError> {
    tx.execute(
        "INSERT INTO db_state (id, state, reset_targets, updated_at) \
         VALUES (1, 'initialized', NULL, ?1) \
         ON CONFLICT(id) DO UPDATE SET \
            state = excluded.state, \
            reset_targets = NULL, \
            updated_at = excluded.updated_at",
        params![now_rfc3339()],
    )?;
    Ok(())
}

/// Opens the tiny state transaction used at the end of initialization.
pub(crate) fn mark_initialized(conn: &mut Connection) -> Result<(), DbError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    write_initialized(&tx)?;
    tx.commit()?;
    Ok(())
}
