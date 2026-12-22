# AGENTS.md

`gr-hook-runtime-x64` — Windows-only `cdylib` shim that compiles `gr-hook-runtime-core` for the `x86_64-pc-windows-msvc` target.

## Responsibilities

- Forwards `DllMain` to `gr_hook_runtime_core::dllmain`. No other logic.

## Conventions

- Exists because `cdylib` outputs are single-target; the host and `xtask` pick the right shim by target triple + arch token (`x64`).
- Built by `xtask` via `cargo build -p gr-hook-runtime-x64 --target x86_64-pc-windows-msvc` and staged into `target/hook-resources/hook/runtime/gr_hook_runtime_x64.dll`.
- Do not add code here — push it into `gr-hook-runtime-core` so both bitness variants stay in sync.
