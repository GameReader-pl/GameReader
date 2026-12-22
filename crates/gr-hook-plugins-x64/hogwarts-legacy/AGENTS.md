# AGENTS.md

`gr-hook-plugins-x64/hogwarts-legacy` — Windows-only per-game HOOK plugin for Hogwarts Legacy (x64). Compiles to a `cdylib` named `hogwarts_legacy_plugin_x64` that the runtime loads into the game process.

## Responsibilities

- Implements the `gr_hook_abi::GamePlugin` trait for Hogwarts Legacy: uses `gr_hook_plugins_core::Unreal4Engine` to detour UE4's `ProcessEvent`, matches the `UI_BP_Subtitle_C::BPAddSubtitleEvent` and `Subtitles::BPAddSubtitleEvent` UFunctions by FName comparison index, reads the FString text parameter at parms+`0x50`, strips the `<Name_Text>…</>` speaker prefix, drops sound-effect `(…)`/`[…]` and spell-only `<i>…</i>` lines, dedupes via `gr_hook_plugins_core::Dedup`, and emits `HookMessage::Subtitle` over the runtime's pipe client.
- Engine discovery (GObjects/GNames/ProcessEvent) is structural — no fixed offsets — so game patches rarely break the hook. Ported from the vuxify reference (`vuxhook-dll-x64/src/games/hogwarts_legacy` + `vuxhook-dll-core`'s UE4 engine).

## Conventions

- Lives under `crates/gr-hook-plugins-x64/` (not at the crates root) so future arch variants (x86, arm64ec) can sit alongside as sibling directories. `xtask`'s `PLUGIN_GROUPS` discovers them by walking each group dir.
- `Cargo.toml` `name` is `gr-hook-plugin-hogwarts`; `lib.name` is `hogwarts_legacy_plugin_x64` (the `cdylib` filename `xtask pack-plugin` packs).
- `manifest.json` next to `Cargo.toml` = `game_id` + `display_name` (the target process is picked per session). `xtask` copies it into the package `.zip` verbatim.
- `unsafe_code` is `allow` crate-wide because raw pointer reads of the ProcessEvent parms buffer are intrinsic to hooking. Keep all `unsafe` inside well-named functions with explicit safety comments.
- The UE4 machinery (GObjects/GNames scans, ProcessEvent detour + matcher state) lives in `gr-hook-plugins-core`'s `ue4` module, not here — this crate only carries game-specific targets, text filters, and emission.
- Packed by `cargo run -p xtask -- pack-plugin hogwarts-legacy` into `hogwarts-legacy_x64.zip` (stored: `manifest.json` + the `.dll`) for upload to a repository or local import. Not bundled with the installer.
