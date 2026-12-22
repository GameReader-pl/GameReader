use std::path::Path;

use gr_core::SoundSettings;

use crate::error::DbError;
use crate::sql_pack_overrides_store::SqlPackOverridesStore;
use crate::sql_repository_store::SqlRepositoryStore;
use crate::sql_settings_repository::SqlSettingsRepository;
use crate::sql_voice_pack_repository::SqlVoicePackRepository;
use crate::sqlite::SqlDatabase;
#[cfg(feature = "test-utils")]
use crate::sqlite::{Collection, StoredDocument};
#[cfg(feature = "test-utils")]
use serde_json::Value;

/// Embedded SQLite document-store handle.
///
/// `open(directory)` keeps the existing AppStorage contract: `directory` is
/// the resolved data directory (including MSIX relocation and its
/// `keep_legacy` fallback), and the database file is
/// `<directory>/gamereader.sqlite3`. Sessions, duck journals, hook files and
/// pack archives remain beside the database.
#[derive(Debug, Clone)]
pub struct Database {
    sql: SqlDatabase,
}

impl Database {
    /// Opens (creating if needed) the SQLite database inside `directory`.
    ///
    /// A legacy SurrealKV store in that directory is detected and removed by
    /// the SQLite startup path before the fresh database is seeded. The reset
    /// is crash-safe and never removes unrelated files or pack archives.
    pub async fn open(directory: &Path) -> Result<Self, DbError> {
        let sql = SqlDatabase::open(directory).await?;
        Ok(Self { sql })
    }

    /// In-memory database for tests with the same schema and default seeds as
    /// the disk-backed engine.
    #[cfg(feature = "test-utils")]
    pub async fn open_memory() -> Result<Self, DbError> {
        let sql = SqlDatabase::open_memory().await?;
        Ok(Self { sql })
    }

    /// The document-store schema is created and verified during `open`; this
    /// remains as the stable startup call site and is intentionally a no-op.
    pub async fn migrate(&self) -> Result<(), DbError> {
        Ok(())
    }

    pub fn settings(&self) -> SqlSettingsRepository<'_> {
        SqlSettingsRepository { db: &self.sql }
    }

    pub fn voice_packs(&self) -> SqlVoicePackRepository<'_> {
        SqlVoicePackRepository { db: &self.sql }
    }

    pub fn repositories(&self) -> SqlRepositoryStore<'_> {
        SqlRepositoryStore { db: &self.sql }
    }

    pub fn pack_overrides(&self) -> SqlPackOverridesStore<'_> {
        SqlPackOverridesStore { db: &self.sql }
    }

    /// Convenience wrapper that loads `SoundSettings` from the settings
    /// repository and returns it. Errors propagate to the caller. Startup
    /// does not use it: `gr-tauri` reads `sound` from the settings it already
    /// loaded.
    pub async fn load_sound_settings(&self) -> Result<SoundSettings, DbError> {
        self.settings()
            .load_all()
            .await
            .map(|all| all.sound)
            .map_err(|e| DbError::Serialize(format!("load sound settings: {e}")))
    }

    /// Drains accepted work, checkpoints and closes the database worker.
    pub async fn close(&self) -> Result<(), DbError> {
        self.sql.close().await
    }

    /// Test-only fixture mutation API. Tests that need to seed corrupt or
    /// legacy-shaped rows use this instead of a raw engine handle; the
    /// methods still write through the document substrate so identity and
    /// index invariants stay meaningful.
    #[cfg(feature = "test-utils")]
    pub fn fixture(&self) -> TestFixture<'_> {
        TestFixture { db: &self.sql }
    }
}

/// Test-only mutation surface for fixture rows.
#[cfg(feature = "test-utils")]
#[derive(Debug, Clone, Copy)]
pub struct TestFixture<'a> {
    db: &'a SqlDatabase,
}

#[cfg(feature = "test-utils")]
impl TestFixture<'_> {
    pub async fn get_document(
        &self,
        collection: Collection,
        id: &str,
    ) -> Result<Option<Value>, DbError> {
        self.db.get_document(collection, id).await
    }

    pub async fn upsert_document(
        &self,
        collection: Collection,
        id: &str,
        doc: Value,
    ) -> Result<(), DbError> {
        self.db.upsert_document(collection, id, &doc).await
    }

    pub async fn delete_document(&self, collection: Collection, id: &str) -> Result<bool, DbError> {
        self.db.delete_document(collection, id).await
    }

    pub async fn list_documents(
        &self,
        collection: Collection,
    ) -> Result<Vec<StoredDocument>, DbError> {
        self.db.list_documents(collection).await
    }

    /// Removes every row of a collection without running adapter cascades.
    /// Used only to reproduce legacy/orphaned database states in tests.
    pub async fn clear_collection(&self, collection: Collection) -> Result<u64, DbError> {
        self.db
            .run(move |connection| {
                let sql = format!("DELETE FROM {}", collection.table());
                let removed = connection.execute(&sql, [])?;
                Ok(removed as u64)
            })
            .await
    }
}
