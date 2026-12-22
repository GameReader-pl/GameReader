use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use crate::{ManifestRequirement, Name, TtsEngine, Version, VoicePackId};

use super::repository_id::RepositoryId;
use super::sort::{SortDir, SortField};

/// Which kind of content a catalog browse query targets. Packs are now the only
/// distributable content type (they self-contain presets/plugins), but the enum
/// is kept so the catalog schema and facets stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ContentType {
    /// Voice-pack entries. The only variant currently served by the catalog.
    VoicePacks,
}

/// Where a browse item originates. Local items are voice packs imported from a
/// `.zip` with no associated repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum CatalogSource {
    /// Imported from a local `.zip` with no associated repository.
    Local,
    /// Sourced from a [`crate::Repository`] entry.
    Repository,
}

/// Filter + pagination parameters for the Discover feed: the cached catalogs
/// of every enabled repository. Local imports never appear here; installed
/// packs are listed by [`crate::LibraryQuery`] instead. Filtering, sorting and
/// pagination are performed server-side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CatalogQuery {
    /// Which kind of content to browse (voice packs today).
    pub content_type: ContentType,
    /// Restrict to entries from any of these repositories. Empty means "every
    /// enabled repository".
    #[serde(default)]
    pub repository_ids: Vec<RepositoryId>,
    /// Free-text search query (matches against `name`).
    #[serde(default)]
    pub search: Option<String>,
    /// Sort field.
    pub sort: SortField,
    /// Sort direction.
    pub sort_dir: SortDir,
    /// Page size.
    pub limit: u32,
    /// Offset into the full result set.
    pub offset: u32,
}

/// A single browse item, flattened so the frontend can render local and
/// repository content uniformly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CatalogItemView {
    /// Content type (voice packs today).
    pub content_type: ContentType,
    /// Whether the item is local or repository-sourced.
    pub source: CatalogSource,
    /// Present for repository items; absent for purely-local imports.
    pub repository_id: Option<RepositoryId>,
    /// Human-readable repository name (for repository items).
    pub repository_name: Option<String>,
    /// Catalog entry UUID (per repository); absent for purely-local imports.
    pub entry_id: Option<Uuid>,
    /// Underlying installed voice pack, when this item is installed/local.
    pub voice_pack_id: Option<VoicePackId>,
    /// Display name.
    pub name: Name,
    /// The version currently advertised by the source: the catalog entry's
    /// latest published version for repository items, or the installed
    /// pack's own version for local imports (which have no upstream to lag
    /// behind). Compare against `installed_version` to detect an available
    /// update — this field alone does not tell you what is actually on disk.
    pub version: Version,
    /// Repository publication timestamp (RFC 3339), absent for local imports.
    pub published_at: Option<String>,
    // u64 isn't exportable by specta-typescript; f64 represents the value
    // losslessly (sizes are well under 2^53). serde still emits an integer.
    /// Pack artifact size in bytes.
    #[specta(type = f64)]
    pub file_size_bytes: u64,
    /// Whether this pack is installed locally.
    pub installed: bool,
    /// The version actually installed on disk, when installed. For
    /// repository items this can lag behind `version` (the catalog's latest)
    /// — see `update_available`. `None` when not installed.
    pub installed_version: Option<Version>,
    /// `true` when this item is installed and the source advertises a newer
    /// version (`installed_version < version`). Always `false` for
    /// not-installed items and for local imports (no upstream to compare
    /// against).
    pub update_available: bool,
    /// `true` for the newest repository publications across every enabled
    /// repository (the Library's "Nowość" badge), regardless of the active
    /// filters. Missing, invalid and future publication dates never qualify;
    /// always `false` for local imports.
    pub is_new: bool,
    /// Pack description.
    pub description: Option<String>,
    /// TTS provider that authored the pack.
    pub tts_engine: Option<TtsEngine>,
    /// Author handle or display name.
    pub author: Option<String>,
    /// Locale hint (BCP-47).
    pub locale: Option<String>,
    /// Optional TTS voice identifier (e.g. ElevenLabs voice id). Copied from
    /// the pack manifest for catalog entries and from `manifest.json` for
    /// installed rows; the pack details hero surfaces it as a badge.
    pub tts_voice: Option<String>,
    /// The pack embeds an OCR preset (advertised by the catalog entry).
    pub has_preset: bool,
    /// The pack embeds a HOOK plugin (advertised by the catalog entry).
    pub has_plugin: bool,
    /// Pre-install browse cover art URL, when advertised.
    pub cover_url: Option<String>,
    /// External prerequisites copied from the pack manifest (e.g. a required
    /// "spolszczenie" mod). Empty for catalog items whose author did not list
    /// any; installed-pack rows carry the same fields via
    /// [`crate::VoicePack`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<ManifestRequirement>,
}

/// A page of browse results plus the total count matching the query (for
/// pagination / infinite scroll).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CatalogPage {
    /// Items on this page.
    pub items: Vec<CatalogItemView>,
    /// Total items matching the query (sum across pages).
    pub total: u32,
}
