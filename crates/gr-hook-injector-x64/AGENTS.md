# AGENTS.md

`gr-hook-injector-x64` — Windows-only binary `gr_hook_injector_x64.exe` for the `x86_64-pc-windows-msvc` target.

## Responsibilities

- Tiny `main.rs` that delegates to `gr_hook_injector_core::run_cli("gr-hook-injector-x64")`. No other logic — the arg parsing and the exit-code mapping (`0` injected / `10` already loaded / `11` access denied / `1` other) live in the core crate so both arch binaries cannot drift.

## Conventions

- Built by `xtask` via `cargo build -p gr-hook-injector-x64 --target x86_64-pc-windows-msvc` and staged into `target/hook-resources/hook/injectors/gr_hook_injector_x64.exe`.
- Exists as a separate binary crate so each is single-target; do not add logic here — push it into `gr-hook-injector-core`.
- Only ever spawned by `gr-hook` for 64-bit target processes.
