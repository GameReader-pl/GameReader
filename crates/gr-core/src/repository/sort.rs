use serde::{Deserialize, Serialize};
use specta::Type;

/// Fields the catalog can be ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum SortField {
    /// Sort by display name (`Title`).
    Title,
    /// Sort by repository publication timestamp, with unknown dates last.
    PublishedAt,
}

/// Sort direction. v1 only ships `Asc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum SortDir {
    /// Ascending order.
    Asc,
    /// Descending order.
    Desc,
}
