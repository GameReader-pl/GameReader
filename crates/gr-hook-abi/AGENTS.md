# AGENTS.md

`gr-hook-abi` — portable stable ABI contract between the in-game runtime and per-game plugin cdylibs. Built on `abi_stable` so plugins can be loaded across FFI boundaries and evolved independently of the host.

## Public API

- `sabi_trait`s `HostServices` (handed to the plugin by the runtime) and `GamePlugin` (implemented by each plugin).
- `HookPluginMod` — versioned `abi_stable` root module + ref newtype, exported by every plugin cdylib.
- `LogLevel`, `HookError`.
- `PluginMetadata` + `GamePlugin::metadata` — **deprecated and unused** (the host never calls it; the process is picked per session). `metadata` is a default method that stays in the trait, in its original position, purely so the vtable layout and `ABI_VERSION = 2` stay compatible with plugin DLLs already shipped in voice packs. New plugins do not implement it. Remove both only as part of the next real ABI break (and bump `ABI_VERSION`).
- `pub const ABI_VERSION: u32 = 2`.

Re-exports `abi_stable` so the runtime and every plugin compile against exactly one version.

## Conventions

- Pure types + trait objects; no I/O, no platform code, no `tracing`. Both `gr-hook-runtime-core` and `gr-hook-plugins-core` depend on this crate.
- Pins `abi_stable` to a single version workspace-wide; do not let downstream crates pick a different one.
- `unsafe_code` is `allow` crate-wide because `abi_stable`'s derives expand to `unsafe impl`s. The intent is macro-generated unsafe only — no hand-written unsafe in this crate.
