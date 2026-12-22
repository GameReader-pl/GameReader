use async_trait::async_trait;
use serde_json::{json, Value};

use gr_core::PackOverridesRepository as PackOverridesRepositoryTrait;
use gr_core::{PackIdentity, PackOverrides, SettingsError};

use crate::sqlite::{Collection, SqlDatabase};
use crate::util::now_rfc3339;

const TABLE_PACK_OVERRIDES: &str = "pack_overrides";

fn db_to_settings_err(e: impl std::fmt::Display) -> SettingsError {
    tracing::warn!(table = TABLE_PACK_OVERRIDES, error = %e, "pack overrides database error");
    SettingsError::database(TABLE_PACK_OVERRIDES, e)
}

/// User-authored per-pack override store, keyed by [`PackIdentity`] rather
/// than the install-time `VoicePackId`. One row per pack holds the whole
/// [`PackOverrides`] serialized into `value_json`.
///
/// Voice-pack insertion and deletion clear this row in the same transaction
/// as the pack metadata change, so updates and reinstalls start from defaults.
#[derive(Debug)]
pub struct SqlPackOverridesStore<'a> {
    pub(crate) db: &'a SqlDatabase,
}

impl SqlPackOverridesStore<'_> {
    #[tracing::instrument(skip(self), err)]
    pub async fn load(&self, key: PackIdentity) -> Result<PackOverrides, SettingsError> {
        let doc = self
            .db
            .get_document(Collection::PackOverrides, &key.to_string())
            .await
            .map_err(db_to_settings_err)?;

        let Some(json) = doc
            .as_ref()
            .and_then(|doc| doc.get("value_json"))
            .and_then(Value::as_str)
        else {
            return Ok(PackOverrides::default());
        };
        match serde_json::from_str::<PackOverrides>(json)
            .ok()
            .filter(|v| v.validate().is_ok())
        {
            Some(overrides) => Ok(overrides),
            None => {
                tracing::warn!(pack_identity = %key, "corrupt/invalid pack overrides row; healing to empty");
                let empty = PackOverrides::default();
                self.persist(key, &empty).await?;
                Ok(empty)
            }
        }
    }

    #[tracing::instrument(skip(self, overrides), err)]
    pub async fn save(
        &self,
        key: PackIdentity,
        overrides: PackOverrides,
    ) -> Result<PackOverrides, SettingsError> {
        overrides.validate()?;
        self.persist(key, &overrides).await?;
        Ok(overrides)
    }

    #[tracing::instrument(skip(self), err)]
    pub async fn clear(&self, key: PackIdentity) -> Result<(), SettingsError> {
        self.db
            .delete_document(Collection::PackOverrides, &key.to_string())
            .await
            .map_err(db_to_settings_err)
            .map(|_| ())
    }

    async fn persist(&self, key: PackIdentity, value: &PackOverrides) -> Result<(), SettingsError> {
        let json = serde_json::to_string(value)
            .map_err(|e| SettingsError::Database(format!("pack overrides serialize {key}: {e}")))?;
        let doc = json!({
            "pack_identity": key.to_string(),
            "value_json": json,
            "updated_at": now_rfc3339(),
        });
        self.db
            .upsert_document(Collection::PackOverrides, &key.to_string(), &doc)
            .await
            .map_err(db_to_settings_err)
    }
}

#[async_trait]
impl PackOverridesRepositoryTrait for SqlPackOverridesStore<'_> {
    async fn load(&self, key: PackIdentity) -> Result<PackOverrides, SettingsError> {
        SqlPackOverridesStore::load(self, key).await
    }

    async fn save(
        &self,
        key: PackIdentity,
        overrides: PackOverrides,
    ) -> Result<PackOverrides, SettingsError> {
        SqlPackOverridesStore::save(self, key, overrides).await
    }

    async fn clear(&self, key: PackIdentity) -> Result<(), SettingsError> {
        SqlPackOverridesStore::clear(self, key).await
    }
}
