# AGENTS.md

`xtask` — build orchestration for the hook subsystem. Two commands:

- `cargo run -p xtask -- build-hook [--release] [--out <dir>]` — builds + stages the **installer machinery** (runtime DLLs + injector exes) under `<out>/hook/{runtime,injectors}` so the Tauri bundler's `bundle.resources` can ship them. **Plugins are not bundled.**
- `cargo run -p xtask -- pack-plugin <game_id> [--release] [--out <dir>]` — builds a per-game plugin crate and writes `<out>/<game_id>_<arch>.zip` (its `manifest.json` + the built `.dll`) — the artifact you upload to a repository or import locally. `<out>` defaults to `target/plugins`.

## `build-hook` pipeline

1. **Runtime DLLs** — `cargo build -p gr-hook-runtime-{x64,x86} --target <triple>` → stage as `gr_hook_runtime_{x64,x86}.dll`.
2. **Injector exes** — `cargo build -p gr-hook-injector-{x64,x86} --target <triple>` → stage as `gr_hook_injector_{x64,x86}.exe`.

## `pack-plugin` pipeline

Walk each `PLUGIN_GROUPS` dir for a crate whose `manifest.json` `game_id` matches; `cargo build -p <package_name> --target <triple>`; the built cdylib name comes from `[lib].name` (fallback: package name with `-`→`_`). Write `<game_id>_<arch>.zip` (stored) = `manifest.json` verbatim + the single `.dll`. A game present in both `PLUGIN_GROUPS` dirs (x64 + x86) produces two zips.

`PLUGIN_GROUPS` lists filesystem dirs for discovery; missing group dirs are a no-op. `crates/gr-hook-plugins-x86` holds the 32-bit plugins: Unity Mono (both LSL games, Trüberbrook) and Visionaire Studio 3 (A New Beginning - Final Cut).

`cargo run -p xtask -- pack-plugin dispatch --release` produces `target/plugins/dispatch_x64.zip`.

`cargo run -p xtask -- pack-plugin well-dweller --release` produces `target/plugins/well-dweller_x64.zip` from the Well Dweller plugin; it is installed/imported like the other game plugins.

## Conventions

- Portable: only depends on `serde`, `serde_json`, `toml`, `zip`. No `windows-sys`, no `tracing` — failures print to stderr and exit non-zero.
- The host (`gr-hook`) expects the machinery layout produced by `build-hook`: `<out>/hook/{runtime,injectors}`. Don't rename the staged subdirs without updating `gr-tauri::commands::session::hook_dir`.
- `--out` for `build-hook` defaults to `<workspace>/target/hook-resources` so `gr-tauri`'s `#[cfg(debug_assertions)]` fallback (`target/hook-resources/hook/`) resolves in dev builds.
- `build-hook` is not a manual step for releases: `tauri.conf.json`'s `beforeBuildCommand` runs `bun run hook:build:release` (`build-hook --release`) on every bundle, so the installer can never ship stale or debug-built machinery. `bun run hook:build` (debug, no `--release`) stays for the `tauri dev` fallback path. Both need the `i686-pc-windows-msvc` target, which `rust-toolchain.toml` installs via its `targets` list; `cargo_build` pre-checks it and errors by name if it is somehow missing.
- The plugin package `manifest.json` = `game_id` + `display_name`; the target process is picked per session; `arch` is sniffed from the DLL's PE header at install time, not declared.

Plugin packaging uses zip 9.1 with default features disabled; plugin ZIP entries remain stored.
