//! The eight JSON document collections and their write invariants.
//!
//! Every collection is one table of `(id TEXT PRIMARY KEY, doc TEXT)` where
//! `doc` is an object JSON document. The table names and SQL identifiers are
//! selected from this closed enum; document ids and values are always bound
//! parameters. The Rust validation here is deliberately about identity and
//! index keys only: unknown fields, null optional fields and intentionally
//! malformed inner `value_json` strings round-trip untouched.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::error::DbError;

/// One of the eight document collections. The order is the canonical order
/// used by the schema, seeds and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Collection {
    Meta,
    Settings,
    Shortcuts,
    Repositories,
    VoicePacks,
    Catalog,
    InstalledVoicePacks,
    PackOverrides,
}

impl Collection {
    pub const ALL: [Self; 8] = [
        Self::Meta,
        Self::Settings,
        Self::Shortcuts,
        Self::Repositories,
        Self::VoicePacks,
        Self::Catalog,
        Self::InstalledVoicePacks,
        Self::PackOverrides,
    ];

    /// Table identifier. This is a compile-time controlled value and is the
    /// only thing interpolated into SQL; ids and documents are bound.
    pub const fn table(self) -> &'static str {
        match self {
            Self::Meta => "meta",
            Self::Settings => "settings",
            Self::Shortcuts => "shortcuts",
            Self::Repositories => "repositories",
            Self::VoicePacks => "voice_packs",
            Self::Catalog => "catalog",
            Self::InstalledVoicePacks => "installed_voice_packs",
            Self::PackOverrides => "pack_overrides",
        }
    }

    /// A stable public name for logs and error messages.
    pub const fn name(self) -> &'static str {
        self.table()
    }
}

/// A document read back from a collection, including the authoritative record
/// key that lives outside the JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDocument {
    pub id: String,
    pub doc: Value,
}

pub(crate) fn get(
    conn: &Connection,
    collection: Collection,
    id: &str,
) -> Result<Option<Value>, DbError> {
    let sql = format!("SELECT doc FROM {} WHERE id = ?1", collection.table());
    let text: Option<String> = conn
        .query_row(&sql, params![id], |row| row.get(0))
        .optional()?;
    text.map(|text| decode(collection, id, &text)).transpose()
}

pub(crate) fn insert(
    conn: &Connection,
    collection: Collection,
    id: &str,
    doc: &Value,
) -> Result<(), DbError> {
    validate(collection, id, doc)?;
    let text = encode(doc)?;
    let sql = format!(
        "INSERT INTO {} (id, doc) VALUES (?1, ?2)",
        collection.table()
    );
    conn.execute(&sql, params![id, text])
        .map(|_| ())
        .map_err(|error| classify_constraint(collection, error))
}

pub(crate) fn upsert(
    conn: &Connection,
    collection: Collection,
    id: &str,
    doc: &Value,
) -> Result<(), DbError> {
    validate(collection, id, doc)?;
    let text = encode(doc)?;
    let sql = format!(
        "INSERT INTO {} (id, doc) VALUES (?1, ?2) \
         ON CONFLICT(id) DO UPDATE SET doc = excluded.doc",
        collection.table()
    );
    conn.execute(&sql, params![id, text])
        .map(|_| ())
        .map_err(|error| classify_constraint(collection, error))
}

pub(crate) fn delete(conn: &Connection, collection: Collection, id: &str) -> Result<bool, DbError> {
    let sql = format!("DELETE FROM {} WHERE id = ?1", collection.table());
    conn.execute(&sql, params![id])
        .map(|affected| affected > 0)
        .map_err(DbError::from)
}

pub(crate) fn list(
    conn: &Connection,
    collection: Collection,
) -> Result<Vec<StoredDocument>, DbError> {
    let sql = format!("SELECT id, doc FROM {} ORDER BY id", collection.table());
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let text: String = row.get(1)?;
        Ok((id, text))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, text) = row?;
        out.push(StoredDocument {
            doc: decode(collection, &id, &text)?,
            id,
        });
    }
    Ok(out)
}

pub(crate) fn count(conn: &Connection, collection: Collection) -> Result<u64, DbError> {
    let sql = format!("SELECT count(*) FROM {}", collection.table());
    let count: i64 = conn.query_row(&sql, [], |row| row.get(0))?;
    u64::try_from(count).map_err(|_| {
        DbError::Schema(format!(
            "{} returned a negative row count",
            collection.table()
        ))
    })
}

fn encode(doc: &Value) -> Result<String, DbError> {
    serde_json::to_string(doc)
        .map_err(|error| DbError::Serialize(format!("document JSON: {error}")))
}

fn decode(collection: Collection, id: &str, text: &str) -> Result<Value, DbError> {
    let doc: Value = serde_json::from_str(text).map_err(|error| DbError::CorruptDocument {
        collection: collection.name(),
        id: id.to_owned(),
        message: error.to_string(),
    })?;
    if !doc.is_object() {
        return Err(DbError::CorruptDocument {
            collection: collection.name(),
            id: id.to_owned(),
            message: "stored document is not a JSON object".to_owned(),
        });
    }
    Ok(doc)
}

fn classify_constraint(collection: Collection, error: rusqlite::Error) -> DbError {
    match &error {
        rusqlite::Error::SqliteFailure(code, _)
            if code.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            DbError::UniqueConstraint {
                collection: collection.name(),
                message: error.to_string(),
            }
        }
        _ => DbError::Sqlite(error),
    }
}

/// Minimal required-field and unique-key validation.
///
/// SQLite's UNIQUE expression indexes allow multiple NULLs, and a CHECK on
/// `doc` only proves that the outer JSON is an object. These checks make a
/// missing or null identity field a typed write error instead of a document
/// that can never be found through its index.
pub(crate) fn validate(collection: Collection, id: &str, doc: &Value) -> Result<(), DbError> {
    if id.is_empty() || id.contains('\0') {
        return invalid(
            collection,
            id,
            "record id must be a non-empty string without NUL",
        );
    }
    if !doc.is_object() {
        return invalid(collection, id, "document must be a JSON object");
    }
    match collection {
        Collection::Meta => {
            if id == "schema_version" {
                require_integer(collection, id, doc, "version")?;
            }
        }
        Collection::Settings => {
            require_string_equal(collection, id, doc, "category", id)?;
            require_string(collection, id, doc, "value_json")?;
        }
        Collection::Shortcuts => {
            require_string_equal(collection, id, doc, "action", id)?;
            let accelerator = require_string(collection, id, doc, "accelerator")?;
            if accelerator.trim().is_empty() {
                return invalid(collection, id, "accelerator must not be empty");
            }
        }
        Collection::Repositories => {
            require_string(collection, id, doc, "name")?;
            let url = require_string(collection, id, doc, "url")?;
            if url.trim().is_empty() {
                return invalid(collection, id, "url must not be empty");
            }
        }
        Collection::VoicePacks => {
            require_string(collection, id, doc, "name")?;
            require_string(collection, id, doc, "version")?;
            let checksum = require_string(collection, id, doc, "checksum")?;
            if checksum.trim().is_empty() {
                return invalid(collection, id, "checksum must not be empty");
            }
            require_string(collection, id, doc, "file_path")?;
        }
        Collection::Catalog => {
            let repository_id = require_string(collection, id, doc, "repository_id")?;
            require_string(collection, id, doc, "content_type")?;
            let entry_id = require_string(collection, id, doc, "entry_id")?;
            let expected = format!("{repository_id}:{entry_id}");
            if expected != id {
                return invalid(
                    collection,
                    id,
                    &format!("record id must be the composite repository:entry key {expected}"),
                );
            }
            require_object(collection, id, doc, "body")?;
        }
        Collection::InstalledVoicePacks => {
            let repository_id = require_string(collection, id, doc, "repository_id")?;
            let entry_id = require_string(collection, id, doc, "entry_id")?;
            require_string(collection, id, doc, "voice_pack_id")?;
            let expected = format!("{repository_id}:{entry_id}");
            if expected != id {
                return invalid(
                    collection,
                    id,
                    &format!("record id must be the composite repository:entry key {expected}"),
                );
            }
        }
        Collection::PackOverrides => {
            require_string(collection, id, doc, "value_json")?;
            if let Some(value) = doc.get("pack_identity") {
                if value.as_str() != Some(id) {
                    return invalid(
                        collection,
                        id,
                        "pack_identity must be absent or equal to the record id",
                    );
                }
            }
        }
    }
    Ok(())
}

fn require_string<'a>(
    collection: Collection,
    id: &str,
    doc: &'a Value,
    field: &str,
) -> Result<&'a str, DbError> {
    doc.get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| DbError::InvalidDocument {
            collection: collection.name(),
            id: id.to_owned(),
            reason: format!("{field} must be a string"),
        })
}

fn require_string_equal(
    collection: Collection,
    id: &str,
    doc: &Value,
    field: &str,
    expected: &str,
) -> Result<(), DbError> {
    let actual = require_string(collection, id, doc, field)?;
    if actual != expected {
        return invalid(collection, id, &format!("{field} must equal the record id"));
    }
    Ok(())
}

fn require_object(
    collection: Collection,
    id: &str,
    doc: &Value,
    field: &str,
) -> Result<(), DbError> {
    if !doc.get(field).is_some_and(Value::is_object) {
        return invalid(collection, id, &format!("{field} must be a JSON object"));
    }
    Ok(())
}

fn require_integer(
    collection: Collection,
    id: &str,
    doc: &Value,
    field: &str,
) -> Result<(), DbError> {
    if doc.get(field).and_then(Value::as_i64).is_none() {
        return invalid(collection, id, &format!("{field} must be an integer"));
    }
    Ok(())
}

fn invalid<T>(collection: Collection, id: &str, reason: &str) -> Result<T, DbError> {
    Err(DbError::InvalidDocument {
        collection: collection.name(),
        id: id.to_owned(),
        reason: reason.to_owned(),
    })
}
