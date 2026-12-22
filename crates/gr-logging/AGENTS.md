# AGENTS.md

`gr-logging` — the structured-logging **adapter**. It installs the global `tracing` subscriber, owns the runtime-reloadable level filter, captures panics to crash files, and prunes old logs. The `tracing` facade is the _port_: every other crate just calls `tracing::{trace,debug,info,warn,error}!` / `#[tracing::instrument]` and never depends on this crate's internals. Only the composition root (`gr-tauri`) calls this crate's API. There is deliberately **no `Logger` trait in `gr-core`** — wrapping `tracing` would lose spans and structured fields and fight the ecosystem.

## File layout

`src/lib.rs` is the public API + module map. Logic is split by concern:

- `src/lib.rs` — `LogConfig`, `LogHandles`, `LogReloadHandle`, `SessionLogs / SessionLogGuard`, and `init`. Builds a layered `Registry`: a reloadable `EnvFilter` (global), a `SessionLayer` that fans every event matching a `session_id` span field into the per-session JSONL file, a JSON layer over a non-blocking daily-rolling file appender (with `.with_file(false).with_line_number(false)` — `target` already carries the module path, and the per-line `log.file`/`log.line` fields alone accounted for ~15 % of the 1 GB/day log files), and — in dev builds only — a pretty ANSI console layer. Uses `Registry::try_init()` (not `init()`) and relies on the `tracing-log` feature of `tracing-subscriber` to install `LogTracer` from inside `try_init` — so a previous subscriber or `log` facade no longer panics the app with `SetLoggerError`; the error is surfaced to `stderr` and the per-session JSONL file still receives events. Returns `LogHandles`, which **must be kept alive for the lifetime of the app** (dropping it stops the background writer); store it in app state. The `session_logs` handle is registered into the global registry, so `GameSession::start` can register a per-session writer by id and the session's `SessionLogGuard` owns it for the lifetime of the session.
- `src/filter.rs` — `effective_directive(is_dev_build, developer_mode) -> String` (pure, unit-tested) and `build_env_filter`. Owns the level-gating policy below. Quiets noisy third-party targets (`sqlx`, `tao`, `wry`, `hyper` → `warn`; every `symphonia_*` crate + format bundle → `warn`) and honors a non-empty `RUST_LOG` override in dev builds only. The `symphonia_*` entries are the dominant noise source: `symphonia_format_ogg`/`symphonia_core` spam per-clip format probes during every OGG decode. WARN/ERROR from those crates still reach the JSON file for crash diagnosis, and a dev build can re-enable them via `RUST_LOG=symphonia_core=debug,...`.
- `src/crash.rs` — `install_panic_hook(log_dir)`. Writes a standalone `crash-<timestamp>.log` with backtrace using **synchronous `std::fs`** (independent of the async appender, so the report survives even when the process is about to abort), emits an `ERROR` event tagged `crash = true`, then chains the previously-installed hook.
- `src/session_writer.rs` — `SessionLogs`, `SessionLogGuard`, and `SessionLayer`. `SessionLogs::register(dir, session_id)` opens `<dir>/session-<id>.log.jsonl` for non-blocking writes and returns a guard whose `Drop` removes the entry from the registry and flushes the worker. The `SessionLayer` is a `tracing_subscriber::Layer` that watches every event and routes it to the registered writer whose session id matches the active span's `session_id` field; events outside a session span are skipped. The id is captured in `on_new_span` and stored in the span's `Extensions`, so the field set recorded by `tracing::info_span!("session", session_id = %id, …)` is read once and reused.
- `src/transcript.rs` — `TRANSCRIPT_TARGET` (`"gr_transcript"`). Events on that target are the user-facing session transcript (detected subtitles, played clips — see `gr-session/AGENTS.md`). They are `INFO` so the session file receives them at release defaults, and the global JSON file layer carries a per-layer `FilterFn` (`is_global_log_event`) that drops them, so the daily log keeps its lifecycle-only `INFO` policy. A dev-build `RUST_LOG` override replaces the whole directive and can therefore hide them.
- `src/retention.rs` — `sweep_old_logs(log_dir, retention_days)` and `sweep_old_session_dirs(sessions_dir, retention_days)`. Best-effort deletion of `gamereader.log.*` / `crash-*.log` files older than the window, plus stale per-session logs under `sessions_dir` whose mtime is older than the window — the flat `session-<uuid>.log.jsonl` files `SessionLogs::register` actually writes, plus a UUID-named directory for forward compatibility with a future nested layout. Anything else is left untouched. Both runs are invoked from `init`.

## Log levels — which to use when

Five levels only (standard `tracing` scale). There is **no FATAL** — an unrecoverable crash is an `ERROR` emitted from the panic/crash path that additionally writes a crash file.

| Level   | Use it for                                                                                                                                                                                                    | Visible when                                                                                                                                                      |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ERROR` | An operation failed and the user/feature is affected; something we'd want to see in a bug report. Includes the crash path (`error!(crash = true, …)`).                                                        | Always                                                                                                                                                            |
| `WARN`  | Recoverable / unexpected-but-handled: a retry, a fallback, a constraint violation mapped to a domain error, a missing-but-optional resource. The app keeps working.                                           | Always                                                                                                                                                            |
| `INFO`  | High-level lifecycle and state transitions a support engineer reading a release log would want: app start/init, session start/stop, voice-pack imported/removed, settings changed. Low volume — not per-item. | Always                                                                                                                                                            |
| `DEBUG` | Developer-oriented detail for diagnosing a problem: per-step progress, decision branches, query parameters, sizes/counts. May be chatty.                                                                      | Dev **and** release builds, but **only when the `developer_mode` setting is on**                                                                                  |
| `TRACE` | Very fine-grained internal flow and metrics: loop iterations, byte offsets, timing probes. Highest volume.                                                                                                    | **Local dev builds only**, and only when `developer_mode` is on. Compile out of release with `tracing`'s `release_max_level_debug` feature if you want zero cost. |

Decision rule when unsure: _would this line still be useful in a shipped release log?_ If yes → `INFO`/`WARN`/`ERROR`. If it's only useful while actively debugging → `DEBUG`. If it's only useful to you, locally, right now → `TRACE`.

### How the gating is enforced

`effective_directive` maps `(is_dev_build, developer_mode)` to a base level:

- release + `developer_mode` off → `info`
- release + `developer_mode` on → `debug`
- dev build + `developer_mode` off → `info`
- dev build + `developer_mode` on → `trace`

This is wrapped in a `reload::Layer`, so the level changes **live** — no restart. The `update_developer_settings` command calls `LogReloadHandle::set_developer_mode(...)`, which rebuilds the filter and swaps it in. `gr-tauri` also applies the persisted `developer_mode` once at startup (after loading settings).

## Emitting logs from other crates

- Depend on the workspace `tracing` (`tracing = { workspace = true }`) — **never** on `gr-logging`.
- Prefer structured fields over string interpolation: `tracing::info!(%id, zip_size_bytes, "imported voice pack")`, not `info!("imported {id} ({zip_size_bytes} bytes)")`. Fields are queryable in the JSON output; the message stays a stable constant.
- Instrument I/O / fallible operations with `#[tracing::instrument(skip(self, …), err)]`. `err` auto-logs an `ERROR` on the `Err` return, so don't also log it by hand. Skip large/secret/non-`Debug` args (`self`, `State`, `AppHandle`, byte buffers).
- The crash field convention is `crash = true` — keep it so crash events are filterable.
- **Do not log per-item on a successful loop.** Emitting one `debug!` per clip / per record / per WAL batch is the single fastest way to bloat the JSON log (a 150k-clip pack validation previously produced 150k near-identical entries). When iterating over a large collection, accumulate counters and emit a single `info!(ok, bad, …, "… complete")` at the end, plus a periodic progress line if the wall-clock would otherwise be opaque. Per-item `warn!`/`error!` on failure paths is still expected — those are the lines a support engineer greps for.

## Output & files

- Location: the per-OS app log dir (`AppHandle::path().app_log_dir()`), resolved by `gr-tauri`.
- File: `gamereader.log.<YYYY-MM-DD>`, one JSON object per line. Console output (dev builds) is the pretty human-readable layer and is _not_ persisted.
- Per-session logs: `<app_data_dir>/gamereader/sessions/<session_id>/session-<session_id>.log.jsonl`, one JSON object per line. Each session is free to log through any `tracing` event emitted inside its `session` span (`gr-session` instruments the producer/pump futures with the span, so every session-scoped event the engine, OCR, HOOK, or audio code emits lands here too) — provided that code stays in the span: `tokio::spawn` and `spawn_blocking` do not inherit it, so a provider that starts its own tasks must instrument them (`.in_current_span()`, or `Span::current().in_scope` on the blocking pool), as `gr-ocr` does). Console output is the same as the global log.
- Crash reports: `crash-<YYYYMMDD-HHMMSS>.log`, plain text with backtrace.
- Retention: files older than 14 days are swept at startup. Log files, crash files, and stale session folders are all covered.

## Initialization contract (in `gr-tauri` setup)

1. Resolve + create the log dir and the sessions dir (`<app_data_dir>/gamereader/sessions`).
2. `install_panic_hook(log_dir.clone())` — first, so any later setup panic is captured.
3. `let logging = init(LogConfig { log_dir, sessions_dir, is_dev_build: cfg!(debug_assertions), developer_mode: false, retention_days: 14 });` — start conservative.
4. After the DB is open and settings load, `logging.reload.set_developer_mode(settings.developer.developer_mode)`.
5. `app.manage(logging)` and `app.manage(reload_clone)` so the writer guard stays alive and the command handler can flip the level. The session writer registry is available via `logging.session_logs`.

`init` installs the **global** subscriber and must be called exactly once.

## Tests

`cargo test -p gr-logging` covers the level-gating matrix (`filter.rs`) and the retention sweep (`retention.rs`, using a `tempfile` dir and `File::set_modified` to backdate mtimes). Keep `effective_directive` pure so the policy stays unit-testable without touching global state.
