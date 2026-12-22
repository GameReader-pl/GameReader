//! The public SQLite document-store handle.
//!
//! This is the backend-neutral `SqlDatabase` boundary the root `Database` and
//! the `Sql*Repository` adapters build on. The worker and reset semantics are
//! owned here; adapters only submit closures that run on the dedicated
//! connection.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::Connection;
#[cfg(feature = "test-utils")]
use rusqlite::OptionalExtension;
use serde_json::Value;

use crate::error::DbError;
use crate::sqlite::document::{self, Collection, StoredDocument};
#[cfg(feature = "test-utils")]
use crate::sqlite::reset::ResetFaultPlan;
use crate::sqlite::reset::{self, ResetFaults};
use crate::sqlite::worker;
#[cfg(feature = "test-utils")]
use crate::sqlite::{pragmas, schema, seed, state};

/// Resolves the SQLite file inside the caller's existing AppStorage data
/// directory. The directory itself is preserved; it is never replaced with a
/// file and sessions, duck journals, hook files and pack archives stay beside
/// the database.
pub fn database_path(directory: &Path) -> PathBuf {
    directory.join("gamereader.sqlite3")
}

/// A cloneable handle to one dedicated SQLite worker thread.
#[derive(Debug, Clone)]
pub struct SqlDatabase {
    worker: Arc<worker::WorkerHandle>,
    database_path: Option<PathBuf>,
}

impl SqlDatabase {
    /// Opens (creating if needed) `<directory>/gamereader.sqlite3`.
    ///
    /// Resolution of the application data directory, including the MSIX
    /// relocation/`keep_legacy` fallback, remains the caller's job; the root
    /// `Database::open(directory)` passes the same `AppStorage::data_dir()` it
    /// already receives. A legacy SurrealKV store in that directory is
    /// detected without loading SurrealDB and removed only after a durable
    /// reset intent is committed.
    pub async fn open(directory: &Path) -> Result<Self, DbError> {
        let directory = directory.to_path_buf();
        let path = database_path(&directory);
        let opened =
            worker::spawn(move || reset::startup_disk(&directory, &ResetFaults::default())).await;
        let worker = match opened {
            Ok(worker) => worker,
            Err(error) => {
                tracing::error!(
                    path = %path.display(),
                    error = %error,
                    "SQLite database open failed; no empty fallback was created"
                );
                return Err(error);
            }
        };
        tracing::info!(path = %path.display(), "SQLite document database opened");
        Ok(Self {
            worker,
            database_path: Some(path),
        })
    }

    /// Opens a private in-memory database with the same schema and seeds. Used
    /// by tests; there is no shared pool of `:memory:` connections.
    #[cfg(feature = "test-utils")]
    pub async fn open_memory() -> Result<Self, DbError> {
        let worker = worker::spawn(startup_memory).await?;
        tracing::info!("in-memory SQLite document database opened");
        Ok(Self {
            worker,
            database_path: None,
        })
    }

    /// Test-only variant that injects failures at the reset intent, deletion
    /// and seed boundaries. Production callers use [`Self::open`].
    #[cfg(feature = "test-utils")]
    pub async fn open_with_faults(
        directory: &Path,
        faults: ResetFaultPlan,
    ) -> Result<Self, DbError> {
        let directory = directory.to_path_buf();
        let path = database_path(&directory);
        let faults = ResetFaults::from(faults);
        let worker = worker::spawn(move || reset::startup_disk(&directory, &faults)).await?;
        Ok(Self {
            worker,
            database_path: Some(path),
        })
    }

    /// The on-disk file, or `None` for the private in-memory worker.
    pub fn file_path(&self) -> Option<&Path> {
        self.database_path.as_deref()
    }

    /// Drains accepted work, checkpoints, closes SQLite and joins the worker
    /// off the caller's async executor.
    ///
    /// The first caller starts a detached close driver; every concurrent or
    /// later caller awaits the same completion. Cancelling one caller cannot
    /// abandon the drain/checkpoint/join, and no caller observes success
    /// before it actually finished. A failed explicit WAL checkpoint (for
    /// example a second connection still pinning the WAL) is reported as
    /// [`DbError::Checkpoint`] after the connection is closed and joined.
    pub async fn close(&self) -> Result<(), DbError> {
        worker::shutdown(&self.worker).await
    }

    pub async fn get_document(
        &self,
        collection: Collection,
        id: &str,
    ) -> Result<Option<Value>, DbError> {
        let id = id.to_owned();
        worker::run(&self.worker, move |connection| {
            document::get(connection, collection, &id)
        })
        .await
    }

    pub async fn insert_document(
        &self,
        collection: Collection,
        id: &str,
        doc: &Value,
    ) -> Result<(), DbError> {
        let id = id.to_owned();
        let doc = doc.clone();
        worker::run(&self.worker, move |connection| {
            document::insert(connection, collection, &id, &doc)
        })
        .await
    }

    pub async fn upsert_document(
        &self,
        collection: Collection,
        id: &str,
        doc: &Value,
    ) -> Result<(), DbError> {
        let id = id.to_owned();
        let doc = doc.clone();
        worker::run(&self.worker, move |connection| {
            document::upsert(connection, collection, &id, &doc)
        })
        .await
    }

    pub async fn delete_document(&self, collection: Collection, id: &str) -> Result<bool, DbError> {
        let id = id.to_owned();
        worker::run(&self.worker, move |connection| {
            document::delete(connection, collection, &id)
        })
        .await
    }

    pub async fn list_documents(
        &self,
        collection: Collection,
    ) -> Result<Vec<StoredDocument>, DbError> {
        worker::run(&self.worker, move |connection| {
            document::list(connection, collection)
        })
        .await
    }

    pub async fn count_documents(&self, collection: Collection) -> Result<u64, DbError> {
        worker::run(&self.worker, move |connection| {
            document::count(connection, collection)
        })
        .await
    }

    /// Adapter boundary: the operation executes with the dedicated connection
    /// on the worker thread; no statement or transaction can cross an await.
    pub(crate) async fn run<T, F>(&self, operation: F) -> Result<T, DbError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, DbError> + Send + 'static,
    {
        worker::run(&self.worker, operation).await
    }

    #[cfg(feature = "test-utils")]
    pub async fn diagnostics(&self) -> Result<SqliteDiagnostics, DbError> {
        let database_path = self.database_path.clone();
        worker::run(&self.worker, move |connection| {
            let pragma = |name: &str| -> Result<String, DbError> {
                let value: String = connection.query_row(
                    // `name` is one of the fixed literals below, never user
                    // input.
                    &format!("PRAGMA {name}"),
                    [],
                    |row| row.get(0),
                )?;
                Ok(value)
            };
            let synchronous: i64 =
                connection.query_row("PRAGMA synchronous", [], |row| row.get(0))?;
            let busy_timeout_ms: i64 =
                connection.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
            let foreign_keys: i64 =
                connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
            let user_version: i64 =
                connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            let state: Option<String> = connection
                .query_row("SELECT state FROM db_state WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .optional()?;
            Ok(SqliteDiagnostics {
                database_path,
                sqlite_version: rusqlite::version().to_owned(),
                journal_mode: pragma("journal_mode")?,
                synchronous,
                busy_timeout_ms,
                foreign_keys: foreign_keys == 1,
                user_version: u32::try_from(user_version).unwrap_or_default(),
                state,
                tables: schema_objects(connection, "table")?,
                indexes: schema_objects(connection, "index")?,
            })
        })
        .await
    }
}

#[cfg(feature = "test-utils")]
fn startup_memory() -> Result<Connection, DbError> {
    let mut connection = Connection::open_in_memory()?;
    pragmas::configure(&connection, true)?;
    schema::bootstrap_schema(&mut connection)?;
    seed::seed_defaults(&mut connection)?;
    state::mark_initialized(&mut connection)?;
    Ok(connection)
}

#[cfg(feature = "test-utils")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteDiagnostics {
    pub database_path: Option<PathBuf>,
    pub sqlite_version: String,
    pub journal_mode: String,
    pub synchronous: i64,
    pub busy_timeout_ms: i64,
    pub foreign_keys: bool,
    pub user_version: u32,
    pub state: Option<String>,
    pub tables: Vec<String>,
    pub indexes: Vec<String>,
}

#[cfg(feature = "test-utils")]
fn schema_objects(connection: &Connection, kind: &str) -> Result<Vec<String>, DbError> {
    let mut statement =
        connection.prepare("SELECT name FROM sqlite_master WHERE type = ?1 ORDER BY name")?;
    let rows = statement.query_map([kind], |row| row.get::<_, String>(0))?;
    let mut names = Vec::new();
    for row in rows {
        names.push(row?);
    }
    Ok(names)
}
