use serde::{Deserialize, Serialize};
use specta::Type;

use super::repository_id::RepositoryId;
use super::sort::{SortDir, SortField};

/// Filters for the "Moja Biblioteka" feed: every installed voice pack, local
/// imports and repository installs alike. It reads the installed packs
/// themselves, so a pack stays listed when its repository is disabled or its
/// catalog entry disappears upstream. Installed packs number in the dozens, so
/// the feed is not paginated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct LibraryQuery {
    /// Restrict to packs installed from any of these repositories. Empty means
    /// "every installed pack, local imports included".
    #[serde(default)]
    pub repository_ids: Vec<RepositoryId>,
    /// Free-text search query (matches against `name`).
    #[serde(default)]
    pub search: Option<String>,
    /// Sort field.
    pub sort: SortField,
    /// Sort direction.
    pub sort_dir: SortDir,
}
