use gr_core::{
    CatalogItemView, CatalogSource, ContentType, ManifestRequirement, Name, RepositoryError,
    RepositoryId, TtsEngine, Version,
};
use serde::{Deserialize, Deserializer};
use uuid::Uuid;

/// Tolerate an explicit SQL `null` (not just a missing key) for a projected
/// boolean: `SELECT body.has_preset AS has_preset` yields `null` when the body
/// predates the capability flags, and serde's `#[serde(default)]` only covers a
/// *missing* key, not a present-but-null value.
fn de_bool_lenient<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(false))
}

/// Tolerate an explicit SQL `null` for a projected `Vec<T>` — used for
/// `body.requirements` whose field didn't exist on older catalog bodies.
fn de_vec_lenient<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

/// Projection of one cached `catalog` row (see `catalog_read::load_catalog`).
/// It carries only what the repository index advertises: install state is
/// joined in at read time, and any legacy `body.installed` / `voice_pack_id`
/// mirror on old rows is deliberately not read.
#[derive(Debug, Deserialize)]
pub struct CatalogRow {
    pub repository_id: String,
    pub repository_name: Option<String>,
    pub entry_id: String,
    pub name: String,
    pub version: String,
    pub published_at: Option<String>,
    pub file_size_bytes: i64,
    pub description: Option<String>,
    pub tts_engine: Option<String>,
    pub author: Option<String>,
    pub locale: Option<String>,
    #[serde(default)]
    pub tts_voice: Option<String>,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub has_preset: bool,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub has_plugin: bool,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default, deserialize_with = "de_vec_lenient")]
    pub requirements: Vec<ManifestRequirement>,
}

impl CatalogRow {
    pub fn into_view(self, content_type: ContentType) -> Result<CatalogItemView, RepositoryError> {
        let repository_id =
            RepositoryId::parse(&self.repository_id).map_err(|e| parse_err("repository id", e))?;
        let entry_id = Uuid::parse_str(&self.entry_id).map_err(|e| parse_err("entry id", e))?;
        let version = Version::parse(&self.version).map_err(|e| parse_err("version", e))?;

        Ok(CatalogItemView {
            content_type,
            source: CatalogSource::Repository,
            repository_id: Some(repository_id),
            repository_name: self.repository_name,
            entry_id: Some(entry_id),
            voice_pack_id: None,
            name: Name::new(self.name),
            version,
            published_at: self.published_at,
            file_size_bytes: self.file_size_bytes as u64,
            // Filled in per read from `install_state`, never stored.
            installed: false,
            installed_version: None,
            update_available: false,
            is_new: false,
            description: self.description,
            tts_engine: self.tts_engine.map(TtsEngine::new),
            author: self.author,
            locale: self.locale,
            tts_voice: self.tts_voice,
            has_preset: self.has_preset,
            has_plugin: self.has_plugin,
            cover_url: self.cover_url,
            requirements: self.requirements,
        })
    }
}

fn parse_err(field: &str, e: impl ToString) -> RepositoryError {
    RepositoryError::Parse(format!("invalid {field} in stored row: {}", e.to_string()))
}
