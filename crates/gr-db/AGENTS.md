# AGENTS.md

`gr-db` — persistence for the application. The runtime backend is the bundled
SQLite JSON document store in `src/sqlite/`; there is no SurrealDB dependency,
no migration helper and no data importer. No domain types of its own —
everything flows from `gr-core`.

## Opening and reset semantics

- `Database::open(directory)` is the only production entry point. The caller
  passes the already-resolved `AppStorage::data_dir()` after MSIX relocation /
  `keep_legacy`; the crate appends `gamereader.sqlite3` inside that directory.
  It never derives a Tauri path, replaces the directory with a file, or moves
  the database to the `library_path` setting. Sessions, duck journals,
  `hook-runtime/`, pack archives and every unrelated file stay beside it.
- On first open, `src/sqlite/reset.rs` detects the old SurrealKV store without
  loading SurrealDB. It removes only the verified store-owned entries
  `manifest/`, `sstables/`, `wal/`, `vlog/` and `MIGRATING`, after committing a
  durable `db_state.state = reset_pending` row and the target list inside the
  SQLite file. Removal is preflighted and refused for symlinks/reparse points;
  `LOCK` is acquired with the same `flock`/`LockFileEx` primitive the old
  engines use, so a running old GameReader fails with `LegacyStoreBusy`.
- A crash at any boundary resumes on the next open: `db_state` is the journal.
  File presence and state are re-read under `LOCK` before a destructive step,
  so a concurrent opener that finished initialization wins over a stale
  fresh/pending decision. A completed database is never reset because legacy
  remnants reappear; the remnants are only logged. Corrupt or newer SQLite is
  refused before any removal. Every deletion/I/O/permission failure leaves a
  recoverable `reset_pending` state, never a silent empty success.
- Old pack archive files are intentionally left on disk, but their database
  rows are gone. There is no scanner/reimport; that product decision belongs to
  the CEO/owner. Users are expected to reinstall/reimport packs.
- The original user database contents are intentionally discarded. No exporter,
  importer, reverse restore, retained backup feature or `tools/legacy-db-export`
  exists.

## Substrate

- Bundled `rusqlite` 0.43 is the only SQLite edge. Disk opens verify
  `journal_mode=WAL`, set `synchronous=FULL`, `busy_timeout=5000` ms,
  `foreign_keys=ON` and `wal_autocheckpoint=1000`; they never fall back to a
  rollback journal. `PRAGMA user_version` is the SQLite schema version (1);
  a newer value returns `DbError::NewerSchema` before DDL/WAL.
- Eight collections are `(id TEXT PRIMARY KEY, doc TEXT CHECK(json_valid(doc)
  AND json_type(doc)='object'))`: `meta`, `settings`, `shortcuts`,
  `repositories`, `voice_packs`, `catalog`, `installed_voice_packs`,
  `pack_overrides`. The 11 named indexes map to two primary keys plus nine
  expression indexes in `src/sqlite/schema.rs`. `db_state` is a separate
  single-row reset/initialized journal.
- `src/sqlite/document.rs` validates only required identity/index fields and
  binds every id/document value. Table names come from the closed `Collection`
  enum. Unknown fields, optional nulls and intentionally malformed inner
  `value_json` strings round-trip untouched. SQLite UNIQUE permits multiple
  NULLs, so missing required keys are typed `InvalidDocument` rather than
  silently unindexable documents.
- One dedicated worker thread owns the `rusqlite::Connection`; a bounded Tokio
  mpsc queue of **32** carries owned closures/replies. Admission reserves a
  slot and sends under the same gate shutdown closes, so an accepted job is
  always ahead of the shutdown sentinel. An accepted job still commits if its
  caller future is cancelled. `close()` starts a detached close driver that
  drains accepted work, runs an explicit `wal_checkpoint(TRUNCATE)` (reporting
  a busy result or SQL error), closes SQLite and joins; every concurrent or
  later close caller awaits the same completion. Dropping the last handle
  drains and exits without blocking an async caller. Startup errors (including
  panics) surface as typed `DbError` values, never as an empty fallback.
- Defaults live in code, not in rows. The OCR baseline is never persisted:
  `load_all` returns `OcrSettings::default()` and bootstrap deletes the `ocr` row
  older releases wrote (a stored copy froze the default at install time, e.g.
  `confidence_threshold` 0.6 after the default became 0.85). The global
  `SoundSettings::playback_speed`/`max_catch_up_speed` have no UI (speed is
  per pack), so `load_sound`/`update_sound` pin them to the code defaults with
  `SoundSettings::pin_code_owned_tempo`. Only values a user can actually edit
  are stored.
- Bootstrap seeds the four eager settings categories (system, sound, overlay,
  developer) with
  `INSERT ... ON CONFLICT DO NOTHING` (never overwrites a saved value), all
  `ShortcutsSettings::default()` actions (skipping a default whose accelerator
  is already claimed and re-adding only missing actions), and the single
  backend-owned official repository (`GameReader Official`,
  `https://voicepack.gamereader.pl`, `built_in = true`, enabled). The official
  seed (`src/sqlite/seed_official.rs`) runs in the same startup transaction,
  after the legacy SurrealKV reset and schema bootstrap, so a legacy profile
  cannot have it wiped. It recognizes equivalent official root spellings
  (host case, explicit `:443`, trailing slashes) and:
  - adopts a sole existing row in place (`json_set`
    name/url/enabled/built_in, plus the newest refresh timestamp), preserving
    its id, install ledger and cached catalog body;
  - consolidates multiple historical equivalent rows into one survivor
    (canonical URL first, then earliest `added_at`, then id); alias catalog and
    ledger rows are re-keyed to the survivor, alias repository rows are deleted
    only after that merge, and installed `voice_packs` rows/`file_path`s are
    never touched, so packs installed from an alias stay usable and
    uninstallable;
  - on a ledger collision the survivor's row wins while its pack row exists,
    otherwise the alias row is promoted; the losing pack row remains a local
    install rather than being deleted.

  The seed is offline-only and idempotent on every open. `library` stays lazy.

## Adapters

`src/lib.rs` is a module map only. The root `Database` owns `SqlDatabase` and
exposes the four backend-neutral adapters:

- `src/sql_settings_repository.rs` — `SqlSettingsRepository`. One
  `value_json` string per settings category; `load_all` deserializes and
  validates each category and self-heals a missing/malformed/invalid blob to
  its `default()` while a storage read failure propagates. `load_sound` and
  `load_library` read one category only. Shortcuts are relational rows with a
  unique accelerator index; `update_shortcuts` replaces the whole set in one
  `BEGIN IMMEDIATE` transaction, so key swaps and same-key rebinds are atomic,
  and conflicts map to `SettingsError::ShortcutConflict`. Adding a field to an
  existing category needs no schema change or migration;
  `SystemSettings::suppress_last_subtitle_replay` round-trips through the same
  category blob, and
  `tests/integration.rs::system_replay_suppression_false_round_trips` pins that
  a stored `false` is not healed back to the `true` default.
- `src/sql_pack_overrides_store.rs` — `SqlPackOverridesStore`, keyed by
  `PackIdentity`. A corrupt/invalid `value_json` heals to empty and is
  re-persisted; a missing row reads as empty without writing.
- `src/sql_voice_pack_repository.rs` plus `voice_pack_insert.rs` /
  `voice_pack_delete.rs` — `SqlVoicePackRepository`. Reads reconstruct the
  authoritative record id into the domain `VoicePack`; writes store the pack
  metadata and embedded preset/plugin/settings bodies. The installed-pack list
  reads newest first by the stored UTC `installed_at`, with ID order for ties
  and undated legacy rows last. Insert and delete run in
  one immediate transaction with the matching `pack_overrides` row and, for
  delete, every ledger row pointing at the pack. A duplicate checksum maps to
  `DuplicateByChecksum`; duplicate IDs and all other statements map to
  `VoicePackError::Database`. A failed insert leaves existing overrides intact.
- `src/sql_repository_store.rs` — `SqlRepositoryStore`: repositories, catalog
  cache and install ledger. `remove` runs the built-in guard, ledger cascade,
  catalog cascade and repository delete in one `BEGIN IMMEDIATE` transaction;
  `set_enabled(false)` reads the guard and updates in that same transaction, so
  protection cannot race the mutation. Both reject a `built_in` row with
  `RepositoryError::ProtectedBuiltIn` (enabling one is allowed); the guard is in
  the store, not only the command, so every backend caller is protected.
  `add` rejects any equivalent official root URL (host case, `:443`, trailing
  slashes) as `DuplicateUrl` before the unique URL index sees it, while
  unrelated duplicate URLs keep the existing index behavior. `replace_catalog`
  deletes and reinserts in one transaction, so a failed refresh leaves the
  previous cache intact. `set_enabled` and `set_last_refreshed` are narrow
  `json_set` updates that retain unknown fields and store booleans/nulls as
  JSON values. `voice_pack_install` reads the ledger row;
  `record_voice_pack_install` is an id-targeted upsert. Legacy repository rows
  without `built_in` decode as `false` (and explicit `null` is tolerated).
- `src/catalog_read.rs`, `src/install_state.rs`, `src/discover_feed.rs`,
  `src/library_feed.rs` — read side. Catalog rows mirror the repository index
  entry only; legacy `body.installed` / `voice_pack_id` mirrors are never read.
  Install state is derived from the ledger joined to existing `voice_packs`
  rows, so orphan ledger rows count as not installed. Both feeds read their
  component rows inside one short transaction and then keep the existing Rust
  algorithms for Unicode search, RFC3339 publication ordering, semantic
  versions, sorting, newest-three and pagination. `pack_summaries` is a lean
  projection without embedded preset/plugin bodies.
- `src/util.rs` only contains `now_rfc3339` (fixed millisecond shape). There is
  no raw-engine escape hatch. Tests seed corrupt/legacy rows through
  `Database::fixture()`, a `test-utils`-only mutation API over the document
  substrate.

## Tests and commands

```sh
cargo test -p gr-db --lib
cargo test -p gr-db --test integration
cargo test -p gr-db --test repository
cargo test -p gr-db --test sqlite_substrate
cargo test -p gr-tauri --test repository_pipeline
cargo clippy -p gr-db --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo doc -p gr-db --no-deps
```

`tests/integration.rs` + `tests/repository.rs` are the 73 preserved nonlegacy
behaviors plus new production-path regressions (catalog rollback, narrow-update
JSON/unknown-field preservation, shortcut swap, storage-failure healing,
integer size). `tests/repository.rs` also covers the official seed/adoption
contract (fresh, idempotent reopen, disabled legacy row with catalog + ledger +
refresh timestamp preserved, duplicate official URL rejection, store-level
disable/remove protection). `tests/sqlite_substrate.rs` covers the file-backed
reset path, all reset fault boundaries, sentinel preservation, WAL/busy/reopen
and the concurrency races using disposable temp directories only, plus the
official seed immediately after a legacy-store reset. Never exercise reset
against a real user store.

Windows open-handle/reparse behavior is compiled under `cfg(windows)` but is
not executed on the Linux development host; macOS and SteamOS/Flatpak runtime
gates are also unverified here. Report those gaps explicitly instead of
claiming the platforms work.
