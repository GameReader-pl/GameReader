//! Bundled SQLite JSON document substrate.
//!
//! The root `Database` and the `Sql*Repository` adapters build on this module;
//! it owns the worker, schema, bootstrap/seed and legacy-store reset.

mod database;
pub(crate) mod document;
mod legacy_reset;
mod pragmas;
mod reset;
mod schema;
mod seed;
mod seed_official;
mod state;
mod worker;

#[cfg(feature = "test-utils")]
pub use database::SqliteDiagnostics;
pub use database::{database_path, SqlDatabase};
pub use document::{Collection, StoredDocument};
#[cfg(feature = "test-utils")]
pub use reset::{ResetFaultPlan, StartupPause};
