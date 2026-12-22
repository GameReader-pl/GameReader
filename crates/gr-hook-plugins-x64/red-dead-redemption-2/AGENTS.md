# AGENTS.md

`gr-hook-plugins-x64/red-dead-redemption-2` — Windows-only per-game HOOK plugin for Red Dead Redemption 2 (x64). Compiles to a `cdylib` named `rdr2_plugin_x64` that the runtime loads into the game process.

## Responsibilities

- Implements the `gr_hook_abi::GamePlugin` trait for RDR2: hooks the in-game subtitle pipeline (RAGE engine), reads the current subtitle text, dedupes via `gr_hook_plugins_core::Dedup`, and emits `HookMessage::Subtitle` over the runtime's pipe client.
- Uses `RageTextProcessor` to normalize the raw buffer (line-break cleanup, g-force marker stripping).

## Conventions

- Lives under `crates/gr-hook-plugins-x64/` (not at the crates root) so future arch variants (x86, arm64ec) can sit alongside as sibling directories. `xtask`'s `PLUGIN_GROUPS` discovers them by walking each group dir.
- `Cargo.toml` `name` is `gr-hook-plugin-rdr2`; `lib.name` is `rdr2_plugin_x64` (the `cdylib` filename `xtask pack-plugin` packs).
- `manifest.json` next to `Cargo.toml` = `game_id` + `display_name` (the target process is picked per session). `xtask` copies it into the package `.zip` verbatim.
- `unsafe_code` is `allow` crate-wide because detour setup and raw pointer reads are intrinsic to hooking. Keep all `unsafe` inside well-named functions with explicit safety comments.
- Packed by `cargo run -p xtask -- pack-plugin red-dead-redemption-2` into `<game_id>_x64.zip` (stored: `manifest.json` + the `.dll`) for upload to a repository or local import. Not bundled with the installer.
