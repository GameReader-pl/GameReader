//! Transactional SQLite schema bootstrap for the JSON document store.
//!
//! The eight document tables all have the same shape:
//!
//! ```sql
//! CREATE TABLE <name> (
//!     id TEXT PRIMARY KEY NOT NULL,
//!     doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object')
//! );
//! ```
//!
//! The 11 Surreal schema indexes map to two primary keys (the redundant
//! record-id indexes) and nine SQLite expression indexes. The schema version
//! lives in `PRAGMA user_version`, independently of the legacy Surreal schema
//! version. A newer file is refused, never silently downgraded.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::DbError;

/// First SQLite document-store schema. The legacy Surreal schema reached 3;
/// this counter starts independently at 1.
pub(crate) const SCHEMA_VERSION: u32 = 1;

const DOCUMENT_TABLES: [&str; 8] = [
    "meta",
    "settings",
    "shortcuts",
    "repositories",
    "voice_packs",
    "catalog",
    "installed_voice_packs",
    "pack_overrides",
];

/// The eight document tables, `db_state`, and their indexes. `IF NOT EXISTS`
/// makes recovery from a crash between DDL statements harmless; a completed
/// file is still verified object-by-object by [`verify_schema`].
const SCHEMA_STATEMENTS: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS meta (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS settings (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS shortcuts (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS repositories (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS voice_packs (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS catalog (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS installed_voice_packs (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    "CREATE TABLE IF NOT EXISTS pack_overrides (\
        id TEXT PRIMARY KEY NOT NULL, \
        doc TEXT NOT NULL CHECK (json_valid(doc) AND json_type(doc) = 'object'))",
    // Explicit application state, separate from the document collections.
    "CREATE TABLE IF NOT EXISTS db_state (\
        id INTEGER PRIMARY KEY CHECK (id = 1), \
        state TEXT NOT NULL CHECK (state IN ('reset_pending', 'initialized')), \
        reset_targets TEXT, \
        updated_at TEXT NOT NULL)",
    // idx_meta_version
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_meta_version \
        ON meta(json_extract(doc, '$.version'))",
    // idx_settings_category
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_settings_category \
        ON settings(json_extract(doc, '$.category'))",
    // idx_shortcuts_accelerator
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_shortcuts_accelerator \
        ON shortcuts(json_extract(doc, '$.accelerator'))",
    // idx_repositories_url (idx_repositories_id is the primary key)
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_repositories_url \
        ON repositories(json_extract(doc, '$.url'))",
    // idx_voice_packs_checksum (idx_voice_packs_id is the primary key)
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_voice_packs_checksum \
        ON voice_packs(json_extract(doc, '$.checksum'))",
    // idx_catalog_lookup
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_catalog_lookup \
        ON catalog(json_extract(doc, '$.repository_id'), \
                  json_extract(doc, '$.content_type'), \
                  json_extract(doc, '$.entry_id'))",
    // idx_ivp_pk
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_ivp_pk \
        ON installed_voice_packs(json_extract(doc, '$.repository_id'), \
                                 json_extract(doc, '$.entry_id'))",
    // idx_ivp_pack
    "CREATE INDEX IF NOT EXISTS idx_ivp_pack \
        ON installed_voice_packs(json_extract(doc, '$.voice_pack_id'))",
    // idx_pack_overrides_pack
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_pack_overrides_pack \
        ON pack_overrides(json_extract(doc, '$.pack_identity'))",
];

const REQUIRED_INDEXES: [&str; 9] = [
    "idx_meta_version",
    "idx_settings_category",
    "idx_shortcuts_accelerator",
    "idx_repositories_url",
    "idx_voice_packs_checksum",
    "idx_catalog_lookup",
    "idx_ivp_pk",
    "idx_ivp_pack",
    "idx_pack_overrides_pack",
];

/// Creates or verifies the schema and returns the stored schema version.
///
/// A file with a newer `user_version` is refused before any DDL or seed runs,
/// so a newer GameReader's data can never be mistaken for a corrupt or fresh
/// store. A version below the current one is created with `IF NOT EXISTS`;
/// the first backend release only has version 1, and future versions add
/// their migration steps here inside the same immediate transaction.
pub(crate) fn bootstrap_schema(conn: &mut Connection) -> Result<(), DbError> {
    let found = read_user_version(conn)?;
    if found > SCHEMA_VERSION {
        return Err(DbError::NewerSchema {
            found,
            supported: SCHEMA_VERSION,
        });
    }

    if found == 0 {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for statement in SCHEMA_STATEMENTS {
            tx.execute_batch(statement)?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        tracing::info!(version = SCHEMA_VERSION, "SQLite document schema created");
    }

    verify_schema(conn)?;
    Ok(())
}

pub(crate) fn read_user_version(conn: &Connection) -> Result<u32, DbError> {
    let raw: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    u32::try_from(raw).map_err(|_| {
        DbError::Schema(format!(
            "PRAGMA user_version returned an invalid value: {raw}"
        ))
    })
}

fn verify_schema(conn: &Connection) -> Result<(), DbError> {
    for table in DOCUMENT_TABLES {
        if !object_exists(conn, "table", table)? {
            return Err(DbError::IncompleteSchema(format!("missing table {table}")));
        }
        require_columns(conn, table, &["id", "doc"])?;
    }
    if !object_exists(conn, "table", "db_state")? {
        return Err(DbError::IncompleteSchema(
            "missing table db_state".to_owned(),
        ));
    }
    require_columns(
        conn,
        "db_state",
        &["id", "state", "reset_targets", "updated_at"],
    )?;
    for index in REQUIRED_INDEXES {
        if !object_exists(conn, "index", index)? {
            return Err(DbError::IncompleteSchema(format!("missing index {index}")));
        }
    }
    Ok(())
}

fn require_columns(conn: &Connection, table: &str, required: &[&str]) -> Result<(), DbError> {
    let mut statement = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
    let mut names = Vec::new();
    for column in columns {
        names.push(column?);
    }
    for required in required {
        if !names.iter().any(|name| name == required) {
            return Err(DbError::IncompleteSchema(format!(
                "table {table} is missing column {required}"
            )));
        }
    }
    Ok(())
}

fn object_exists(conn: &Connection, kind: &str, name: &str) -> Result<bool, DbError> {
    let exists: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = ?1 AND name = ?2",
        rusqlite::params![kind, name],
        |row| row.get(0),
    )?;
    Ok(exists > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_has_the_expected_eleven_index_mappings() {
        // The two redundant record-id indexes are primary keys; the remaining
        // nine are expression indexes named in the VUX-34/VUX-36 contract.
        assert_eq!(REQUIRED_INDEXES.len(), 9);
        assert_eq!(DOCUMENT_TABLES.len(), 8);
        let unique = SCHEMA_STATEMENTS
            .iter()
            .filter(|statement| statement.contains("CREATE UNIQUE INDEX"))
            .count();
        let nonunique = SCHEMA_STATEMENTS
            .iter()
            .filter(|statement| statement.contains("CREATE INDEX"))
            .count();
        assert_eq!(unique + nonunique, 9);
    }
}
