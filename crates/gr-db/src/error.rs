use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("schema bootstrap failed: {0}")]
    Schema(String),
    #[error("serialization error: {0}")]
    Serialize(String),
    /// A SQLite operation failed. Startup and worker failures keep this typed
    /// rather than turning into a process abort or an empty database.
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// File-system work around the SQLite file failed (creating the directory,
    /// opening the legacy lock, resetting the legacy store).
    #[error("database I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The file was written by a newer GameReader. It is never downgraded,
    /// overwritten or treated as a fresh database.
    #[error(
        "database schema version {found} is newer than the supported version {supported}; \
         use a newer GameReader"
    )]
    NewerSchema { found: u32, supported: u32 },
    /// An existing SQLite file lacks part of the expected schema. Opening it
    /// as if it were complete would silently lose data.
    #[error("database schema is incomplete: {0}")]
    IncompleteSchema(String),
    /// The database directory cannot use WAL, e.g. it is on a read-only or
    /// network filesystem. The app never falls back to a silently weaker
    /// journal mode.
    #[error("SQLite refused WAL mode (reported {mode}); a writable local database directory is required")]
    WalUnavailable { mode: String },
    /// A submitted write carried a required field or index key that is absent,
    /// null or inconsistent with its record id.
    #[error("{collection} document {id} is invalid: {reason}")]
    InvalidDocument {
        collection: &'static str,
        id: String,
        reason: String,
    },
    /// The document collided with a unique expression index.
    #[error("unique constraint failed for {collection}: {message}")]
    UniqueConstraint {
        collection: &'static str,
        message: String,
    },
    /// A row returned by the database is not the object JSON this substrate
    /// stores.
    #[error("{collection} document {id} is corrupt: {message}")]
    CorruptDocument {
        collection: &'static str,
        id: String,
        message: String,
    },
    /// The dedicated worker stopped accepting work, usually because it panicked
    /// or was closed while a request was in flight.
    #[error("database worker is unavailable: {0}")]
    WorkerUnavailable(String),
    /// The worker has been explicitly closed; no new work is accepted.
    #[error("database worker is closed")]
    WorkerClosed,
    /// The explicit WAL checkpoint before an explicit close did not complete.
    /// The worker still drains, closes and joins; close reports the failure so
    /// a busy or failed checkpoint is never mistaken for success. Another
    /// connection holding a WAL snapshot is the common cause.
    #[error("SQLite WAL checkpoint failed during close: {message}")]
    Checkpoint { message: String },
    /// The legacy SurrealKV store is held by another process. Reset never
    /// removes a store while an old writer can still use it.
    #[error(
        "legacy GameReader database at {path} is in use; close every old GameReader \
         process and start this version again"
    )]
    LegacyStoreBusy { path: PathBuf },
    /// A name that should be a legacy-store entry has an unexpected type or is
    /// a symlink/reparse point. Nothing is removed when this is reported.
    #[error("unsafe legacy store entry at {path}: {reason}")]
    UnsafeLegacyEntry { path: PathBuf, reason: String },
    /// The SQLite file itself has an unexpected type or is a symlink/reparse
    /// point. It is never followed or replaced.
    #[error("unsafe SQLite database path at {path}: {reason}")]
    UnsafeDatabasePath { path: PathBuf, reason: String },
    /// The explicit reset state or journal is unreadable or inconsistent.
    #[error("database reset state is invalid: {0}")]
    InvalidState(String),
    /// A legacy-store removal or seed step failed. The SQLite reset intent is
    /// left durable, so the next open retries; this is never converted into a
    /// successful empty startup.
    #[error("legacy store reset failed during {stage}: {message}")]
    Reset { stage: String, message: String },
}
