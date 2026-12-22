//! First-open legacy-store reset and SQLite initialization.
//!
//! The reset is deliberately kept out of the public handle module: it runs
//! only while the worker starts, holds the legacy `LOCK` for the whole
//! operation, and persists `db_state = reset_pending` before the first
//! removal. A failure leaves the intent durable and returns an error; the next
//! open resumes.
//!
//! File-presence and `db_state` reads before the lock are only fast paths for
//! choosing between a fresh and an existing database. Every destructive
//! decision is re-read under the `LOCK`, so an opener that lost a startup race
//! to another opener that finished initialization cannot reset the completed
//! database or delete remnants that appeared afterwards.

use std::fs;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::DbError;
use crate::sqlite::legacy_reset::{self, LegacyEntry, LegacyStoreLock};
use crate::sqlite::{pragmas, schema, seed, state};

pub(crate) fn startup_disk(directory: &Path, faults: &ResetFaults) -> Result<Connection, DbError> {
    fs::create_dir_all(directory).map_err(|source| DbError::Io {
        path: directory.to_path_buf(),
        source,
    })?;
    let path = crate::sqlite::database_path(directory);
    let presence = database_presence(&path)?;
    // Test-only pause after the first decision and before the lock that
    // authorizes destructive work. Production builds compile this to a no-op.
    faults.pause("startup_presence");
    match presence {
        Presence::Missing | Presence::Empty => initialize_fresh(directory, &path, faults),
        Presence::File => open_existing(directory, &path, faults),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Missing,
    Empty,
    File,
}

fn database_presence(path: &Path) -> Result<Presence, DbError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Presence::Missing),
        Err(source) => Err(DbError::Io {
            path: path.to_path_buf(),
            source,
        }),
        Ok(metadata) => {
            if legacy_reset::is_reparse_point(&metadata) {
                return Err(DbError::UnsafeDatabasePath {
                    path: path.to_path_buf(),
                    reason: "symlink/reparse point".to_owned(),
                });
            }
            if !metadata.is_file() {
                return Err(DbError::UnsafeDatabasePath {
                    path: path.to_path_buf(),
                    reason: "not a regular file".to_owned(),
                });
            }
            if metadata.len() == 0 {
                Ok(Presence::Empty)
            } else {
                Ok(Presence::File)
            }
        }
    }
}

fn initialize_fresh(
    directory: &Path,
    path: &Path,
    faults: &ResetFaults,
) -> Result<Connection, DbError> {
    // Acquire the old engine's own lock before looking at the store. A
    // running old GameReader holds this file, so the reset fails closed
    // instead of racing a live writer. Creating an absent LOCK is the same
    // metadata the legacy engine creates on every open.
    let lock = LegacyStoreLock::acquire(directory)?;

    // The presence check ran before the lock. Re-check it while holding the
    // lock: another opener may have created and fully initialized the SQLite
    // file in that window. In that case this open must take the normal
    // existing path; it must not treat legacy remnants that appeared after
    // initialization as reset targets.
    if matches!(database_presence(path)?, Presence::File) {
        drop(lock);
        return open_existing(directory, path, faults);
    }

    let detected = legacy_reset::detect(directory)?;
    // Validate the whole tree before creating the SQLite file or committing a
    // reset intent. Unsafe entries therefore need no recovery state at all.
    legacy_reset::preflight(directory, &detected)?;
    let mut connection = Connection::open(path)?;
    pragmas::configure(&connection, false)?;
    schema::bootstrap_schema(&mut connection)?;

    if detected.is_empty() {
        seed::seed_defaults(&mut connection)?;
        state::mark_initialized(&mut connection)?;
        tracing::debug!(
            path = %directory.display(),
            "no legacy SurrealKV store found; fresh SQLite database initialized"
        );
    } else {
        tracing::info!(
            path = %directory.display(),
            entries = ?legacy_reset::names(&detected),
            "legacy SurrealKV store detected; resetting before first SQLite use"
        );
        perform_reset(&mut connection, directory, &detected, faults)?;
    }
    drop(lock);
    Ok(connection)
}

fn open_existing(
    directory: &Path,
    path: &Path,
    faults: &ResetFaults,
) -> Result<Connection, DbError> {
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;

    // Refuse a newer file before WAL pragmas or DDL can touch it.
    let version = schema::read_user_version(&connection)?;
    if version > schema::SCHEMA_VERSION {
        return Err(DbError::NewerSchema {
            found: version,
            supported: schema::SCHEMA_VERSION,
        });
    }
    pragmas::configure(&connection, false)?;
    schema::bootstrap_schema(&mut connection)?;

    // This first read selects the fast path only; it is deliberately retained
    // across the test-only pause below so a stale `reset_pending` decision
    // still reaches `resume_reset`. The authoritative decision is re-read
    // under the lock in `resume_reset` after a concurrent opener may have
    // completed initialization.
    let first_state = state::read_state(&connection)?;
    // Test-only pause after the first state read and before the lock that
    // authorizes a resume. A concurrent opener can complete initialization
    // while this open waits here; the retained decision is revalidated under
    // the lock in `resume_reset`.
    faults.pause("existing_state_read");
    match first_state {
        Some(row) if row.state == state::DbState::Initialized => {
            warn_about_remnants(directory);
            seed::seed_defaults(&mut connection)?;
        }
        // Pending, or `None` for a schema transaction that committed without a
        // state row (an interrupted fresh initialization). Both are re-read
        // under the lock before anything is deleted or journaled.
        _ => resume_reset(&mut connection, directory, faults)?,
    }
    Ok(connection)
}

fn warn_about_remnants(directory: &Path) {
    let remnants = legacy_reset::detect_for_warning(directory);
    if !remnants.is_empty() {
        tracing::warn!(
            path = %directory.display(),
            entries = ?remnants,
            "legacy SurrealKV files remain beside an initialized SQLite database; \
             leaving them untouched"
        );
    }
}

/// Re-reads the durable state while holding the legacy/reset lock before any
/// destructive work.
///
/// The first state read happens before the lock so ordinary opens of an
/// initialized database never contend with a running old app. That read is
/// only a fast path: another opener can finish initialization between it and
/// lock acquisition. The decision that can write `reset_pending` or delete
/// entries is therefore made exclusively from this second, authoritative read.
fn resume_reset(
    connection: &mut Connection,
    directory: &Path,
    faults: &ResetFaults,
) -> Result<(), DbError> {
    let lock = LegacyStoreLock::acquire(directory)?;
    match state::read_state(connection)? {
        Some(row) if row.state == state::DbState::Initialized => {
            tracing::info!(
                path = %directory.display(),
                "another opener completed SQLite initialization before this open acquired \
                 the reset lock; leaving legacy remnants untouched"
            );
            warn_about_remnants(directory);
            seed::seed_defaults(connection)?;
        }
        Some(row) => resume_pending(connection, directory, &row.reset_targets, faults)?,
        None => resume_pending(connection, directory, &[], faults)?,
    }
    drop(lock);
    Ok(())
}

fn resume_pending(
    connection: &mut Connection,
    directory: &Path,
    recorded_targets: &[String],
    faults: &ResetFaults,
) -> Result<(), DbError> {
    let detected = legacy_reset::detect(directory)?;
    let targets = legacy_reset::merge_targets(recorded_targets, &detected)?;
    legacy_reset::preflight(directory, &targets)?;
    if targets.is_empty() {
        tracing::info!(
            path = %directory.display(),
            "no legacy store entries remain; completing interrupted SQLite initialization"
        );
        faults.before_seed()?;
        seed::seed_defaults(connection)?;
        faults.after_seed()?;
        state::mark_initialized(connection)?;
    } else {
        tracing::info!(
            path = %directory.display(),
            entries = ?legacy_reset::names(&targets),
            "resuming legacy SurrealKV store reset"
        );
        perform_reset(connection, directory, &targets, faults)?;
    }
    Ok(())
}

fn perform_reset(
    connection: &mut Connection,
    directory: &Path,
    targets: &[LegacyEntry],
    faults: &ResetFaults,
) -> Result<(), DbError> {
    faults.before_intent()?;

    // The intent is committed before the first removal. A crash from here on
    // leaves reset_pending in the SQLite file, so the next open resumes
    // instead of treating a half-removed store as success.
    let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    state::write_reset_pending(&tx, &legacy_reset::names(targets))?;
    tx.commit()?;
    faults.after_intent()?;

    legacy_reset::preflight(directory, targets)?;
    for entry in targets {
        faults.before_delete(entry.name())?;
        legacy_reset::remove_one(directory, *entry)?;
        faults.after_delete(entry.name())?;
    }

    faults.before_seed()?;
    seed::seed_defaults(connection)?;
    faults.after_seed()?;
    state::mark_initialized(connection)?;
    tracing::info!(
        path = %directory.display(),
        entries = ?legacy_reset::names(targets),
        "legacy SurrealKV store removed; SQLite database initialized"
    );
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ResetFaults {
    fail_before_intent: bool,
    fail_after_intent: bool,
    fail_before_delete: Option<String>,
    fail_after_delete: Option<String>,
    fail_before_seed: bool,
    fail_after_seed: bool,
    #[cfg(feature = "test-utils")]
    pause: Option<StartupPause>,
}

impl ResetFaults {
    fn pause(&self, point: &'static str) {
        #[cfg(feature = "test-utils")]
        if let Some(pause) = &self.pause {
            pause.run(point);
        }
        #[cfg(not(feature = "test-utils"))]
        let _ = point;
    }

    fn before_intent(&self) -> Result<(), DbError> {
        if self.fail_before_intent {
            injected("before_intent")
        } else {
            Ok(())
        }
    }

    fn after_intent(&self) -> Result<(), DbError> {
        if self.fail_after_intent {
            injected("after_intent")
        } else {
            Ok(())
        }
    }

    fn before_delete(&self, entry: &str) -> Result<(), DbError> {
        if self.fail_before_delete.as_deref() == Some(entry) {
            injected(&format!("before_delete:{entry}"))
        } else {
            Ok(())
        }
    }

    fn after_delete(&self, entry: &str) -> Result<(), DbError> {
        if self.fail_after_delete.as_deref() == Some(entry) {
            injected(&format!("after_delete:{entry}"))
        } else {
            Ok(())
        }
    }

    fn before_seed(&self) -> Result<(), DbError> {
        if self.fail_before_seed {
            injected("before_seed")
        } else {
            Ok(())
        }
    }

    fn after_seed(&self) -> Result<(), DbError> {
        if self.fail_after_seed {
            injected("after_seed")
        } else {
            Ok(())
        }
    }
}

fn injected(stage: &str) -> Result<(), DbError> {
    Err(DbError::Reset {
        stage: stage.to_owned(),
        message: "injected test failure".to_owned(),
    })
}

/// Test-only pause between a startup decision and the lock that authorizes
/// destructive work.
///
/// This exists so the concurrent-startup regressions can suspend one opener
/// exactly after it made a stale decision and resume it after another opener
/// completed initialization. Production builds do not compile it.
#[cfg(feature = "test-utils")]
#[derive(Clone)]
pub struct StartupPause {
    hook: std::sync::Arc<dyn Fn(&'static str) + Send + Sync>,
}

#[cfg(feature = "test-utils")]
impl StartupPause {
    /// Creates a pause hook. `point` is a stable label:
    /// `"startup_presence"` after the initial file-presence check and
    /// `"existing_state_read"` after the first `db_state` read.
    pub fn new(hook: impl Fn(&'static str) + Send + Sync + 'static) -> Self {
        Self {
            hook: std::sync::Arc::new(hook),
        }
    }

    fn run(&self, point: &'static str) {
        (self.hook)(point);
    }
}

#[cfg(feature = "test-utils")]
impl std::fmt::Debug for StartupPause {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("StartupPause(..)")
    }
}

/// Test-only reset failure plan. Names use the exact shipped entry names.
#[cfg(feature = "test-utils")]
#[derive(Debug, Clone, Default)]
pub struct ResetFaultPlan {
    pub fail_before_intent: bool,
    pub fail_after_intent: bool,
    pub fail_before_delete: Option<String>,
    pub fail_after_delete: Option<String>,
    pub fail_before_seed: bool,
    pub fail_after_seed: bool,
    /// Optional barrier between the initial decision and the reset lock.
    pub pause: Option<StartupPause>,
}

#[cfg(feature = "test-utils")]
impl From<ResetFaultPlan> for ResetFaults {
    fn from(plan: ResetFaultPlan) -> Self {
        Self {
            fail_before_intent: plan.fail_before_intent,
            fail_after_intent: plan.fail_after_intent,
            fail_before_delete: plan.fail_before_delete,
            fail_after_delete: plan.fail_after_delete,
            fail_before_seed: plan.fail_before_seed,
            fail_after_seed: plan.fail_after_seed,
            pause: plan.pause,
        }
    }
}
