//! Default rows for a fresh SQLite database and for actions added since a
//! previous launch.
//!
//! Every insert is insert-if-missing. Reopening a database must never reset a
//! user's settings, shortcut remap or other document to `default()`. A
//! shortcut whose default accelerator is already claimed by another action is
//! skipped, exactly like the previous CREATE-and-ignore-conflict seed.

use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde_json::json;

use gr_core::{
    DeveloperSettings, OverlaySettings, ShortcutsSettings, SoundSettings, SystemSettings,
};

use crate::error::DbError;
use crate::sqlite::schema::SCHEMA_VERSION;
use crate::sqlite::seed_official;
use crate::util::now_rfc3339;

pub(crate) fn seed_defaults(conn: &mut Connection) -> Result<(), DbError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    seed_defaults_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn seed_defaults_in_tx(tx: &Transaction<'_>) -> Result<(), DbError> {
    seed_meta_schema_version(tx)?;
    seed_category(tx, "system", &SystemSettings::default())?;
    seed_category(tx, "sound", &SoundSettings::default())?;
    remove_legacy_ocr_baseline(tx)?;
    seed_category(tx, "overlay", &OverlaySettings::default())?;
    seed_category(tx, "developer", &DeveloperSettings::default())?;
    seed_shortcuts(tx)?;
    seed_official::seed_official_repository(tx)?;
    Ok(())
}

fn seed_meta_schema_version(tx: &Transaction<'_>) -> Result<(), DbError> {
    let doc = json!({ "version": SCHEMA_VERSION });
    tx.execute(
        "INSERT INTO meta (id, doc) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        params![
            "schema_version",
            serde_json::to_string(&doc).map_err(json_error)?
        ],
    )?;
    Ok(())
}

fn seed_category<T: serde::Serialize>(
    tx: &Transaction<'_>,
    category: &str,
    value: &T,
) -> Result<(), DbError> {
    let value_json = serde_json::to_string(value).map_err(json_error)?;
    let doc = json!({
        "category": category,
        "value_json": value_json,
        "updated_at": now_rfc3339(),
    });
    tx.execute(
        "INSERT INTO settings (id, doc) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        params![category, serde_json::to_string(&doc).map_err(json_error)?],
    )?;
    Ok(())
}

/// Earlier releases persisted the global OCR baseline. It is code now
/// (`OcrSettings::default()`), so a stored row can only be stale.
fn remove_legacy_ocr_baseline(tx: &Transaction<'_>) -> Result<(), DbError> {
    tx.execute("DELETE FROM settings WHERE id = ?1", params!["ocr"])?;
    Ok(())
}

fn seed_shortcuts(tx: &Transaction<'_>) -> Result<(), DbError> {
    let defaults = ShortcutsSettings::default();
    for binding in &defaults.bindings {
        let action = binding.action.as_str();
        let doc = json!({
            "action": action,
            "accelerator": binding.accelerator,
            "updated_at": now_rfc3339(),
        });
        // Any uniqueness conflict is intentionally ignored: the common case
        // is an action added in a later release, while a user may have already
        // bound that default accelerator to a different action. Startup must
        // not steal it.
        tx.execute(
            "INSERT INTO shortcuts (id, doc) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
            params![action, serde_json::to_string(&doc).map_err(json_error)?],
        )?;
    }
    Ok(())
}

fn json_error(error: serde_json::Error) -> DbError {
    DbError::Serialize(format!("seed JSON: {error}"))
}
