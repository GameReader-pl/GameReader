# AGENTS.md

`gr-hook-injector-core` — Windows-only same-arch `LoadLibrary` injection logic shared by the bitness-matched injector exes (`gr-hook-injector-x64` / `gr-hook-injector-x86`).

## Public API

- `Args` — clap-derived `--pid <u32>` and `--runtime <path>` flags.
- `run(args)` — full entry: skip if the runtime module is already loaded in the target, otherwise open the process, allocate and write the DLL path, and run `LoadLibraryW` there via `CreateRemoteThread`. Returns `InjectOutcome`.
- `run_cli(program)` — the whole body of both arch binaries' `main`; owns the exit-code mapping so it has one definition.
- `InjectOutcome` — `Injected | AlreadyLoaded`. Both are success.
- `InjectError` — `AccessDenied | Other`. `AccessDenied` is split out because the host acts on it.
- `inject` — the lower-level `LoadLibraryW` + `CreateRemoteThread` primitive (used by `run`; exposed for tests).
- `is_module_loaded(pid, file_name)` — toolhelp module snapshot of the target.

## Exit codes are the contract

The host may launch the injector **elevated**, through the shell's `runas` verb, when the game
runs as administrator. `ShellExecuteExW` cannot redirect stdio, so the process exit code is the
only channel that survives that path. The sentinels live in `gr-hook-ipc`:

| Code | Meaning |
| --- | --- |
| `0` | injected |
| `INJECTOR_EXIT_ALREADY_LOADED` (10) | runtime already mapped; nothing done — the host reattaches over the pipe |
| `INJECTOR_EXIT_ACCESS_DENIED` (11) | `OpenProcess` denied — the host retries the spawn elevated |
| `1` | anything else (message on stderr, captured only on the non-elevated path) |

## Module pre-check

`is_module_loaded` compares by **file name**, case-insensitively, never by full path: two
copies of the runtime in one process would derive the same pid-based pipe name and fight over
the host's server, so any copy counts. Snapshot failures are not a refusal — `LoadLibraryW` is
idempotent, so the injector logs and injects anyway.

The check lives here rather than in the host because the injector is what runs elevated: a
medium-integrity host cannot snapshot an elevated game's modules at all. It is the second line
of defence behind the host's pipe probe, which has already established that no resident runtime
answered.

## Conventions

- Hand-rolled rather than `dll-syringe`: `dll-syringe` is nightly-only on `windows-sys 0.59`, and matching injector bitness to the target sidesteps WOW64 cross-arch PE parsing entirely.
- Bitness must match the target process: the x64 injector only injects 64-bit processes, the x86 injector only 32-bit. The host (`gr-hook`) decides which to spawn via `HookArch`.
- The injector never touches the pipe. The runtime's `DllMain` derives the pipe name from its own pid and connects back on its own.
- Windows-only; `windows-sys` and `winapi` use is concentrated here so the injector binaries stay small.
