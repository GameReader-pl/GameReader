# AGENTS.md

`gr-hook-ipc` — portable cross-process protocol shared by the host (`gr-hook`), the injectors (`gr-hook-injector-*`), and the in-game runtime (`gr-hook-runtime-*`).

## Public API

- `HookMessage` — newline-delimited JSON message format carried over the named pipe. The host sends `HookMessage::Init { plugin_dll_path, label }` as the first line (bootstrap handoff); the runtime streams the rest back.
- `pipe_name(pid)` — deterministic pipe name `\\.\pipe\gr_hook_<pid>`. Both sides derive it from the target pid, so no shared temp/filesystem state is needed to rendezvous.
- `HookArch` — `X64 | X86`, used to select runtime/injector variants.
- `LogLevel` — mirrors `tracing` levels so host + runtime log lines share a pipeline.
- `INJECTOR_EXIT_ALREADY_LOADED` (10) / `INJECTOR_EXIT_ACCESS_DENIED` (11) — the injector's sentinel process exit codes. They live here because they are a host↔injector contract, and they are typed constants rather than parsed text because an elevated injector (`ShellExecuteExW` + `runas`) has no stdio at all. Values start at 10: `0` is success, `1` is the injectors' generic failure, `2` is clap's usage error.

## Conventions

- Transport-agnostic: no `windows-sys`, no FFI, no tokio. Pure data + serde. Safe to depend on from any crate in the workspace, Windows or not.
- Wire format changes are breaking — bump `HookMessage`'s tag list deliberately and document on the type.
- One schema source of truth for host, injector, and runtime; if you add a field, all three must understand it before the change ships.
- **Session reattach added no `HookMessage` variant, on purpose.** A second session reuses `Init` + `Ready` verbatim, and pipe EOF already signals "session stopped" *and* "host died" — the runtime's response to both is identical. A `Bye`/`Shutdown` variant would be a redundant path that a host crash can never take, demoting the EOF path that must always work. It also matters that a *resident* runtime can be an older build than the host (the app was updated while the game ran): a frozen wire keeps that case behaving as it always did.
