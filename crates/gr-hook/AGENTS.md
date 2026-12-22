# AGENTS.md

`gr-hook` — game-hook subtitle source (host side). Implements `gr_core::SubtitleProvider` so the session consumes subtitles read directly from the game, emitting `gr_core::DetectedSubtitle`s into the session's `DetectionSink`.

It is the **host orchestrator** for the hook subsystem (see the design plan and the `hook-subtitle-provider-design` memory). It does **not** inject anything itself: all injection lives in the sidecar injector exes. Given an **already-installed plugin `.dll`** (staged on disk by the install/import path) plus the **pid of the chosen game window**, it reattaches to a runtime already in the game or spawns the matching-arch injector to put one there, hands the runtime its config over the pipe, and pumps subtitles off the pipe. It also owns **staging** — unzipping a plugin `.zip` at install/import time.

## Architecture

Generic runtime DLLs (`gr-hook-runtime-x64/x86`) + per-game plugin DLLs (`abi_stable`, built from `gr-hook-plugins-*`) + sidecar injectors (`gr-hook-injector-x64/x86`). Contracts live in `gr-hook-abi` (in-process plugin ABI) and `gr-hook-ipc` (cross-process pipe protocol + injector exit codes). Plugins are distributed as a `.zip` holding `manifest.json` + one `.dll`; the composition root installs/imports them into the app data dir and stores them in the DB (`plugins` table). `arch` is sniffed from the DLL's PE header, not declared.

## Staging (install / import, cross-platform)

- `arch_of_dll(path)` — read the PE COFF `Machine` field → `HookArch` (`0x8664`→x64, `0x14c`→x86).
- `stage_plugin(zip, dest_dir)` — `read_manifest` the zip's `manifest.json` (`game_id`, `display_name`), extract its single `.dll` into `dest_dir` (a stable app-data folder, never `%TEMP%`), and sniff its arch → `StagedPlugin`.

## `run(sink, shutdown)` flow (Windows only)

1. `resolve_plan` — use `config.pid` (the chosen game window's owner, resolved by the caller); a pid whose arch cannot be read is reported as *"no longer running"*, except when `OpenProcess` fails with `ERROR_ACCESS_DENIED` (protected / anti-cheat process, integrity mismatch) — that process very likely still exists, so it gets an actionable "run as administrator" message instead. Otherwise guard the arch against `config.arch`. Resolve the matching-arch runtime DLL + injector and verify `config.plugin_dll` exists (no extraction — it's already on disk). Then pass the runtime and injector through `config.payloads` (`PayloadPublisher`) so the game and an elevated injector can open them; the plan carries the published paths. The plugin is used where it is installed (the library is readable in every install layout); publishing it would put every pack's `plugin.dll` under one name.
2. `server::create` the tokio named-pipe **server** (`\\.\pipe\gr_hook_<pid>`), with explicit permissions (see *Pipe permissions*), retrying ~1 s on `ERROR_ACCESS_DENIED` so a stop-then-start does not lose the race against the previous instance's teardown.
3. **Reattach probe** — wait `REATTACH_PROBE_TIMEOUT` (2 s) on `server.connect()`. A runtime left in the game by an earlier session polls for this pipe twice a second, so its silence is the only "do we need to inject?" test that needs no privileges. That matters: injecting into an elevated game means a UAC prompt, and this probe is what keeps it to **one prompt per game launch** instead of one per session.
4. Only if nothing answered: `injector::spawn`, then wait `RUNTIME_CONNECT_TIMEOUT` (35 s) — enough for the runtime's plugin-install ladder (~26 s) with margin.
5. Send `HookMessage::Init { plugin_dll_path, label }` as the first line, then `pipe::pump` reads newline-delimited `HookMessage`s → `sink.emit` for subtitles, `tracing` for logs/errors.

`pump` returns on EOF (game closed) or on the `shutdown` watch signal. Returning drops the server, which closes the pipe — the signal the in-game runtime waits for before listening for the next session, which is why `SubtitleProvider::stop` is implemented rather than relying on the session's abort.

## Elevation

`elevation::is_process_elevated(pid) && !elevation::is_self_elevated()` ⇒ launch the injector
through `elevate::run_elevated` (`ShellExecuteExW` + `runas`). It has no stdio, so the
injector's exit code carries every outcome (`gr_hook_ipc::INJECTOR_EXIT_*`).

If the token check said "not elevated" but the injector still reports
`INJECTOR_EXIT_ACCESS_DENIED`, the spawn is retried once elevated — the kernel's answer beats
ours. A declined prompt (`ERROR_CANCELLED`) or unavailable UAC (`ERROR_ACCESS_DENIED`) becomes
an actionable message, not a 35 s timeout. The app is never self-elevated behind the user's
back: restarting it would tear down audio, the overlay, and the running session.

## Pipe permissions

The runtime opens the pipe read+write from inside the game, with the **game's** rights. With
default permissions an elevated GameReader's pipe is writable only by administrators and SYSTEM,
so a game started normally was injected and then refused (`injected but no callback`, 35 s).
`pipe_security.rs` therefore grants read+write to the account read from the game's token (ours
when that token is unreadable) and labels the pipe medium integrity. Never go back to
`ServerOptions::create`, and keep `max_instances(1)`: write access to a pipe includes adding
server instances, so without the limit another process of that account could answer the runtime
and name its own plugin DLL. All four host/game elevation combinations must connect. The
`pipe_security` tests open the pipe with a UAC-filtered token, and one of them pins that an
elevated host's default permissions refuse it, so the regression is covered without an
elevated test run.

`rights.rs` reads both sides once per session. `hook pipe server created` (debug, so developer mode only) logs `host_elevated`,
`game_elevated` and `same_account` (never the SID), and a connect timeout after a fresh injection adds
advice when the host is elevated, the game is not, and the runtime log shows `os error 5`. Log these from `run`, not from `resolve_plan`: a
`spawn_blocking` closure has no session span, so its events miss the per-session log.

## File layout

- `payload_publisher.rs` — `PayloadPublisher` port: "give me a path to this file that a process outside the app can load". Implementations: `in_place_payloads.rs` (`InPlacePayloads`, classic install) and `copied_payloads.rs` (`CopiedPayloads`, Microsoft Store install: content-addressed `<blake3[..16]>/<original file name>` copies written via a `.partial` rename, best-effort pruning of superseded builds and interrupted `.partial` copies; a build still mapped into a game is locked and kept). Unchanged content must keep its path, and the file name must stay the source's — the injector detects a resident runtime by module file name, so a hashed name would get a second runtime injected.
- `config.rs` — `HookConfig` (`plugin_dll`, `arch`, `pid`, `label`, runtime/injector dirs, `payloads`), built by the composition root (`gr-tauri`) from the pack's embedded plugin + the pid of the chosen capture window.
- `provider.rs` — `HookSubtitleProvider`: `run` plus the `watch`-based cooperative `stop`.
- `manifest.rs` — `PluginManifest` (`game_id`, `display_name`) + `read_manifest` (reads `manifest.json` from a zip).
- `staging.rs` — `arch_of_dll` + `stage_plugin` (cross-platform).
- `platform/` (cfg windows) — `mod.rs` orchestration + `Plan`, `proc.rs` (`IsWow64Process2` arch detection), `elevation.rs` (token elevation checks), `elevate.rs` (`ShellExecuteExW` `runas` spawn), `token.rs` (token + account SID), `rights.rs`, `pipe_security.rs`, `injector.rs` (plain vs elevated spawn + exit-code mapping), `server.rs` (pipe creation with bounded retry), `pipe.rs` (tokio pipe pump).
- Non-Windows: `run` returns `SessionError::Provider("… only available on Windows")`.

## Conventions

- Mostly safe; `unsafe` is confined to `platform/{proc,token,elevation,elevate,pipe_security}.rs`. Lints allow `unsafe_code` for that.
- Errors map to `SessionError::Provider(String)` (non-fatal to the session by design) and reach the user as a toast via the `provider-error` event — write them for a player, not a developer.
- Keep the session as the mediator: emit detections into the `DetectionSink`, never bypass `SubtitleProvider`.
- The runtime can be bootstrapped only once per game process, so treat "already there" as the normal case, not an error path.

Plugin archives use zip 9.1. DLL discovery propagates filename-decoding errors with the archive path and entry index.
