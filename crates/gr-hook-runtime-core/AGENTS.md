# AGENTS.md

`gr-hook-runtime-core` — Windows-only generic in-game runtime engine. The shared logic both bitness variants (`gr-hook-runtime-x64` / `gr-hook-runtime-x86`) compile into a `cdylib` and the injector loads into the target process.

## Responsibilities

- Connect to the host's named pipe (name derived from our own pid via `pipe_name`).
- Read the host's `HookMessage::Init { plugin_dll_path, label }` as the first pipe line.
- Load the named per-game plugin cdylib via `abi_stable` (the `HookPluginMod` root).
- Hand the plugin a `HostServices` backed by Win32 memory reads, the in-tree inline detour engine (`detour/`), and the pipe client.
- Stream `HookMessage`s (subtitles, logs, errors) back over the pipe.
- **Serve one host session after another** — see below. The runtime lives as long as the game.

## Session loop (`session_loop.rs`)

`bootstrap` never returns: it loops `connect → serve → disconnect → wait for the next host`.

Injection can bootstrap the runtime only **once** per process — `LoadLibraryW` on an
already-mapped DLL returns the existing module and does not re-run `DLL_PROCESS_ATTACH` — so
being reusable is the runtime's job, not the injector's. A runtime that exits its bootstrap
thread strands the game: nothing can reach it again until the game is relaunched.

Therefore **no error is fatal**. Every failure is reported (over the pipe when it is still
open, always to `%TEMP%\gr_hook_runtime_<pid>.log` via `init::fallback_log`) and the loop
continues — including a failed plugin install, which the next session retries from scratch.

Between sessions the runtime polls `CreateFileW` on the pipe every 500 ms
(`PipeClient::reconnect_blocking`). The host's reattach probe is sized against that poll.

A failed connect logs the Windows error: `os error 2` means no host is listening, `os error 5`
means the host's pipe refused the game's rights. While polling, error 2 (idle) and
231 (the previous session's host has not closed its end yet) are silent: `fallback_log`
overwrites the file, so logging them would erase why the session failed. Any other error is
logged when it first appears, not on every poll.

The host sends nothing after `Init`, so a broken pipe is the disconnect signal: it means
"session stopped" *or* "host died", and both want the same response. That is why there is no
`Bye`/`Shutdown` wire message — it would add a redundant path that a host crash could never
take, leaving the path that must always work rarely exercised.

## Never park in a read (this hung RDR2)

The pipe handle is **synchronous** (no `FILE_FLAG_OVERLAPPED`), and Windows serialises I/O on
a synchronous file object: an outstanding `ReadFile` blocks any `WriteFile` another thread
issues on the same handle, for the read's entire duration. The runtime writes from the
**game's** threads — plugin detour callbacks calling `emit_subtitle` — so a bootstrap thread
parked in `ReadFile` freezes the game the moment the first subtitle appears. That shipped once
and showed up as `AppHangB1` on `RDR2.exe`, timestamped to the first subtitle.

So `pipe_read.rs` never leaves an I/O request outstanding: every `ReadFile` is preceded by
`PeekNamedPipe` and bounded by the byte count it reports as already buffered, and waiting is
done by sleeping between peeks. `wait_for_disconnect` polls; it does not read.

`pipe_read::tests::a_game_thread_send_is_not_blocked_by_the_disconnect_watcher` pins this: it
runs the sends on their own thread with a channel timeout, because a regression blocks them
forever and a hanging test is no test at all.

## One plugin per game process (`plugin_slot.rs`)

The first `Init` wins; later sessions reuse what is loaded and never re-`install()`:

- `abi_stable`'s `RootModule::load_from` is `statics.root_mod.try_init(…)`, so a second
  `load_from_file` with a **different path silently returns the first library's root module**.
- Plugins keep their host handle in a process-global `OnceLock` ("first load in the process
  wins"), and the detour engine refuses a target it has already patched, so a second
  `install()` reports `already detoured by this runtime` rather than re-hooking anything.

A later session naming a different plugin path gets a `Log { Warn }` and the resident plugin.
In practice that path difference is benign — two voice packs for the same game ship the same
plugin binary staged under their own pack directories. Switching to a genuinely different
plugin needs a game restart.

`GamePlugin::uninstall` is deliberately never called: detour teardown/re-installation is the
fragile part (it is what the ~26 s install ladder exists for), and keeping the hooks live is
what makes a reattach cost half a second.

## Public API

- `bootstrap` — the bootstrap-thread body; diverges (`-> !`).
- `dllmain` — forwarded by the per-arch shims.

## Conventions

- Run the Windows suite with `cargo test --locked -p gr-hook-runtime-core -- --test-threads=1`.
  Parallel tests have crashed the test process with `STATUS_ACCESS_VIOLATION`.
  Windows CI runs this suite separately from the other workspace tests.

- Windows-only: free use of `windows-sys`, `iced-x86`, raw pointers. `cfg(windows)` is implied.
- All Win32 handles checked for `INVALID_HANDLE_VALUE` / null; `dwSize` fields set explicitly after `zeroed()`.
- The detour engine is in-tree (`detour/`) rather than `minhook`/`retour`/`dobby`. What large
  games exhaust is the **address space**, not the technique: the 5-byte `E9 rel32` patch can only
  reach ±2GB, and libraries that search a conservative fraction of that window report "out of
  memory" while reachable pages are still free (this is what broke the Hogwarts Legacy hook
  intermittently). Owning the allocator lets the search cover the full rel32 reach and lets the
  trampoline — whose jumps are absolute — be placed anywhere. Instruction relocation goes
  through `iced-x86`'s `BlockEncoder`, never a hand-rolled length decoder.
- Plugin ABI is the `gr-hook-abi` contract — never call plugin internals directly.
- **`PipeClient` threading invariant:** `connect` / `reconnect_blocking` / `try_recv_line` /
  `recv_line_within` / `wait_for_disconnect` / `disconnect` run only on the bootstrap thread;
  `send` runs on the game's own threads (plugin detour callbacks). Nothing else may close the
  handle, or `disconnect` would race an in-flight read onto a reused handle value.
- **Nothing on the bootstrap thread may block the game.** Keep syscalls off the handle mutex
  (`send` holds it across `WriteFile`), and keep every pipe operation instantaneous — see the
  "never park in a read" section above. When in doubt, poll and sleep.
- Anything on the `emit_subtitle` path runs on a game thread for the game's whole life —
  including the long stretches when no session is connected. Check `PipeClient::is_connected`
  and bail before allocating, serialising, or touching the filesystem. (`diag::diag` opens a
  file per call; it is for failures the pipe cannot report, never for per-subtitle tracing.)
