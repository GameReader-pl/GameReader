use std::collections::HashSet;
use std::str::FromStr;

use async_trait::async_trait;
use rusqlite::TransactionBehavior;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

use gr_core::SettingsRepository as SettingsRepositoryTrait;
use gr_core::{
    AllSettings, DeveloperSettings, LibrarySettings, OcrSettings, OverlaySettings, SettingsError,
    ShortcutAction, ShortcutBinding, ShortcutsSettings, SoundSettings, SystemSettings,
};

use crate::sqlite::document;
use crate::sqlite::{Collection, SqlDatabase};
use crate::util::now_rfc3339;

const CATEGORY_SYSTEM: &str = "system";
const CATEGORY_SOUND: &str = "sound";
const CATEGORY_OVERLAY: &str = "overlay";
const CATEGORY_DEVELOPER: &str = "developer";
const CATEGORY_LIBRARY: &str = "library";

const TABLE_SETTINGS: &str = "settings";
const TABLE_SHORTCUTS: &str = "shortcuts";

fn db_to_settings_err(table: &'static str, e: impl std::fmt::Display) -> SettingsError {
    tracing::warn!(table, error = %e, "settings database error");
    SettingsError::database(table, e)
}

#[derive(Debug)]
pub struct SqlSettingsRepository<'a> {
    pub(crate) db: &'a SqlDatabase,
}

impl SqlSettingsRepository<'_> {
    #[tracing::instrument(skip(self), err)]
    pub async fn load_all(&self) -> Result<AllSettings, SettingsError> {
        let system: SystemSettings = self
            .load_or_heal(CATEGORY_SYSTEM, |s: SystemSettings| {
                s.validate().map(|()| s)
            })
            .await?;
        let sound = self.load_sound().await?;
        // The OCR baseline is code, never persisted: a stored copy would
        // drift from `OcrSettings::default()` and silently change what every
        // pack without its own tuning resolves to.
        let ocr = OcrSettings::default();
        let overlay: OverlaySettings = self
            .load_or_heal(CATEGORY_OVERLAY, |s: OverlaySettings| {
                s.validate().map(|()| s)
            })
            .await?;
        let developer: DeveloperSettings = self
            .load_or_heal(CATEGORY_DEVELOPER, |s: DeveloperSettings| {
                s.validate().map(|()| s)
            })
            .await?;
        let library = self.load_library().await?;

        let shortcuts = self.load_shortcuts().await?;

        Ok(AllSettings {
            system,
            sound,
            ocr,
            overlay,
            developer,
            shortcuts,
            library,
        })
    }

    /// Loads just the sound category. The volume hotkey runs this on every
    /// keypress, where [`Self::load_all`]'s five other category reads plus the
    /// shortcuts read would all be discarded.
    #[tracing::instrument(skip(self), err)]
    pub async fn load_sound(&self) -> Result<SoundSettings, SettingsError> {
        self.load_or_heal(CATEGORY_SOUND, |mut s: SoundSettings| {
            s.pin_code_owned_tempo();
            s.validate().map(|()| s)
        })
        .await
    }

    /// Loads just the library category. Every voice-pack command resolves the
    /// library root first, so this runs on each list/import/remove/cover read —
    /// [`Self::load_all`]'s other five category reads plus the shortcuts read
    /// would be discarded there.
    #[tracing::instrument(skip(self), err)]
    pub async fn load_library(&self) -> Result<LibrarySettings, SettingsError> {
        self.load_or_heal(CATEGORY_LIBRARY, |s: LibrarySettings| {
            s.validate().map(|()| s)
        })
        .await
    }

    async fn load_or_heal<T, F>(&self, category: &str, heal: F) -> Result<T, SettingsError>
    where
        T: DeserializeOwned + Serialize + Default,
        F: Fn(T) -> Result<T, SettingsError>,
    {
        let healthy = match self.load_json(category).await? {
            Some(json) => serde_json::from_str::<T>(&json)
                .ok()
                .and_then(|v| heal(v).ok()),
            None => None,
        };
        match healthy {
            Some(value) => Ok(value),
            None => {
                let value = T::default();
                self.persist(category, &value).await?;
                Ok(value)
            }
        }
    }

    /// Reads only the stored `value_json` string. A missing or non-string
    /// field is treated as a corrupt category and healed; a document read
    /// failure is a storage error and is never overwritten with defaults.
    async fn load_json(&self, category: &str) -> Result<Option<String>, SettingsError> {
        let doc = self
            .db
            .get_document(Collection::Settings, category)
            .await
            .map_err(|e| db_to_settings_err(TABLE_SETTINGS, e))?;
        Ok(doc
            .as_ref()
            .and_then(|doc| doc.get("value_json"))
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    async fn persist<T: Serialize>(&self, category: &str, value: &T) -> Result<(), SettingsError> {
        let json = serde_json::to_string(value)
            .map_err(|e| SettingsError::Database(format!("settings serialize {category}: {e}")))?;
        let doc = json!({
            "category": category,
            "value_json": json,
            "updated_at": now_rfc3339(),
        });
        self.db
            .upsert_document(Collection::Settings, category, &doc)
            .await
            .map_err(|e| db_to_settings_err(TABLE_SETTINGS, e))
    }

    #[tracing::instrument(skip(self), fields(check_updates_automatically = s.check_updates_automatically, minimize_to_tray = s.minimize_to_tray))]
    pub async fn update_system(&self, s: SystemSettings) -> Result<SystemSettings, SettingsError> {
        s.validate()?;
        self.persist(CATEGORY_SYSTEM, &s).await?;
        Ok(s)
    }

    #[tracing::instrument(skip(self), fields(volume = s.volume, audio_ducking = s.audio_ducking))]
    pub async fn update_sound(&self, mut s: SoundSettings) -> Result<SoundSettings, SettingsError> {
        s.pin_code_owned_tempo();
        s.validate()?;
        self.persist(CATEGORY_SOUND, &s).await?;
        Ok(s)
    }

    #[tracing::instrument(skip(self), fields(enabled = s.enabled, mode = ?s.mode))]
    pub async fn update_overlay(
        &self,
        s: OverlaySettings,
    ) -> Result<OverlaySettings, SettingsError> {
        s.validate()?;
        self.persist(CATEGORY_OVERLAY, &s).await?;
        Ok(s)
    }

    #[tracing::instrument(skip(self), fields(developer_mode = s.developer_mode))]
    pub async fn update_developer(
        &self,
        s: DeveloperSettings,
    ) -> Result<DeveloperSettings, SettingsError> {
        s.validate()?;
        self.persist(CATEGORY_DEVELOPER, &s).await?;
        Ok(s)
    }

    #[tracing::instrument(skip(self), fields(library_path = ?s.library_path))]
    pub async fn update_library(
        &self,
        s: LibrarySettings,
    ) -> Result<LibrarySettings, SettingsError> {
        s.validate()?;
        self.persist(CATEGORY_LIBRARY, &s).await?;
        Ok(s)
    }

    pub async fn load_shortcuts(&self) -> Result<ShortcutsSettings, SettingsError> {
        let rows = self
            .db
            .list_documents(Collection::Shortcuts)
            .await
            .map_err(|e| db_to_settings_err(TABLE_SHORTCUTS, e))?;

        let mut bindings: Vec<ShortcutBinding> = Vec::with_capacity(rows.len());
        for row in rows {
            let action_str = row
                .doc
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| SettingsError::Database("shortcuts row missing action".to_string()))?
                .to_owned();
            let accelerator = row
                .doc
                .get("accelerator")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    SettingsError::Database("shortcuts row missing accelerator".to_string())
                })?
                .to_owned();
            let action = ShortcutAction::from_str(&action_str)
                .map_err(|_| SettingsError::UnknownShortcutAction { action: action_str })?;
            bindings.push(ShortcutBinding {
                action,
                accelerator,
            });
        }
        let order: std::collections::HashMap<&'static str, usize> = ShortcutAction::all()
            .iter()
            .enumerate()
            .map(|(i, a)| (a.as_str(), i))
            .collect();
        bindings.sort_by_key(|b| order.get(b.action.as_str()).copied().unwrap_or(usize::MAX));

        Ok(ShortcutsSettings { bindings })
    }

    #[tracing::instrument(skip(self, s), fields(bindings = s.bindings.len()))]
    pub async fn update_shortcuts(
        &self,
        s: ShortcutsSettings,
    ) -> Result<ShortcutsSettings, SettingsError> {
        self.write_shortcuts(&s).await?;
        Ok(s)
    }

    async fn write_shortcuts(&self, s: &ShortcutsSettings) -> Result<(), SettingsError> {
        let mut accelerators = HashSet::with_capacity(s.bindings.len());
        let mut actions = HashSet::with_capacity(s.bindings.len());
        for binding in &s.bindings {
            if binding.accelerator.trim().is_empty() {
                return Err(SettingsError::InvalidAccelerator);
            }
            if !actions.insert(binding.action.as_str()) {
                return Err(SettingsError::Constraint(format!(
                    "duplicate shortcut action `{}`",
                    binding.action.as_str()
                )));
            }
            if !accelerators.insert(binding.accelerator.clone()) {
                return Err(SettingsError::ShortcutConflict {
                    accelerator: binding.accelerator.clone(),
                });
            }
        }

        let bindings: Vec<(String, String)> = s
            .bindings
            .iter()
            .map(|binding| {
                (
                    binding.action.as_str().to_owned(),
                    binding.accelerator.clone(),
                )
            })
            .collect();

        self.db
            .run(move |connection| {
                // Replace the whole set in one transaction: a failed swap or
                // replacement leaves the previous bindings untouched.
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                tx.execute("DELETE FROM shortcuts", [])?;
                for (action, accelerator) in bindings {
                    let doc = json!({
                        "action": action,
                        "accelerator": accelerator,
                        "updated_at": now_rfc3339(),
                    });
                    document::insert(&tx, Collection::Shortcuts, &action, &doc)?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(|e| db_to_settings_err(TABLE_SHORTCUTS, e))
    }
}

#[async_trait]
impl SettingsRepositoryTrait for SqlSettingsRepository<'_> {
    async fn load_all(&self) -> Result<AllSettings, SettingsError> {
        SqlSettingsRepository::load_all(self).await
    }

    async fn update_system(&self, s: SystemSettings) -> Result<SystemSettings, SettingsError> {
        SqlSettingsRepository::update_system(self, s).await
    }

    async fn update_sound(&self, s: SoundSettings) -> Result<SoundSettings, SettingsError> {
        SqlSettingsRepository::update_sound(self, s).await
    }

    async fn update_overlay(&self, s: OverlaySettings) -> Result<OverlaySettings, SettingsError> {
        SqlSettingsRepository::update_overlay(self, s).await
    }

    async fn update_developer(
        &self,
        s: DeveloperSettings,
    ) -> Result<DeveloperSettings, SettingsError> {
        SqlSettingsRepository::update_developer(self, s).await
    }

    async fn load_shortcuts(&self) -> Result<ShortcutsSettings, SettingsError> {
        SqlSettingsRepository::load_shortcuts(self).await
    }

    async fn update_shortcuts(
        &self,
        s: ShortcutsSettings,
    ) -> Result<ShortcutsSettings, SettingsError> {
        SqlSettingsRepository::update_shortcuts(self, s).await
    }

    async fn update_library(&self, s: LibrarySettings) -> Result<LibrarySettings, SettingsError> {
        SqlSettingsRepository::update_library(self, s).await
    }
}
