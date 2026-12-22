# Well Dweller x64 plugin

This crate ports the active `C:\src\REGAME-NEW\games\WELL-DWELLER\hook.js` and `plugin.py` into the gr2 native hook ABI. The source analysis is for the 8.12.2026 GameMaker Studio 2 YYC x64 executable. `manifest.json` names `well-dweller`.

## Capture

- `hook.rs` uses the GMS2 function index to find the unique `scribble93::ENTRY_FUNCTION_NAME` entry by its retained name. It installs a normal five-argument function detour through the host's `install_detour` service and forwards the pointer result returned by the original. No AOB, inline assembly, or mid-function patch is needed. `RtlCaptureStackBackTrace` finds the first game frame, which identifies the direct caller for `sites.rs`.
- `capture.rs` receives Scribble's entry arguments: `R9D` is the count and the fifth stack argument is the raw variant-pointer array. `gr_hook_plugins_core::text_renderers::scribble93` decodes the type-1 first argument and removes Scribble markup. Game pointers are read through the host's guarded `read_bytes`.
- `sites.rs` filters the caller's retained `gml_Object_o_*` name using the same TextBox/intro/cutscene selection and two TextBox exclusions as the source `plugin.py`. It uses `gr_hook_plugins_core::game_engines::gms2::GameMakerFunctionIndex`, so return RVAs may move between game builds. That shared adapter parses the PE x64 exception table and RIP-relative GML name reference; it does not contain Well Dweller's event policy.
- Scribble markup is removed before emission. The same caller/raw-text pair can emit again after a 500 ms gap, matching the source prototype's Draw-frame suppression.

## Update boundary and checks

The retained-name lookup survives address shifts and ordinary recompilation while Scribble's name, five-argument calling convention, and YYC prolog convention remain intact. The plugin refuses to install if the name is absent or ambiguous or the PE exception table is invalid. If a future build changes the argument or string variant representation, or strips function names, re-check the executable and update this plugin instead of adding a blind offset fallback. Caller identification now depends on Windows stack walking, which must be verified in-game after this port.

The 8.12.2026 executable was checked statically: exactly one function resolves to `gml_Script_scribble`, and all 53 source-selected return sites resolve to their expected GML object event names through the PE table and prolog. The native entry detour, stack trace, and 500 ms recurrence behavior have not yet been verified during in-game interactions. Run `cargo test -p gr-hook-plugin-well-dweller --lib` and `cargo run -p xtask -- pack-plugin well-dweller --release` after changes; import `target/plugins/well-dweller_x64.zip` for live testing. Game hook plugins are not bundled into the installer.
