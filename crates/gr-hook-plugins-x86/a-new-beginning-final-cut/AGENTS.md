# A New Beginning - Final Cut x86 plugin

Ports `D:\Games\GOG\A New Beginning - Final Cut\hook\hook.js` (Frida) to the native hook ABI.
Visionaire Studio 3.7.1 player, 32-bit. `game_id`: `a-new-beginning-final-cut`.

All capture logic lives in `gr_hook_plugins_core::game_engines::vis3`; this crate only supplies
`build.rs` — the `Vis3Build` of the GOG `anb.exe` (SHA-256
`f98defb5dcb0ee677d41253c70dc832660e0a51e0f251230ce1e71487dc62efa`): module name, the seven
code-site RVAs, and the game-singleton and movie subtitle-handler globals. The image has no
`.reloc` and no DYNAMICBASE, so it always loads at `0x400000`.

## Capture

In-game speech (foreground show, background creation, later owner updates) and movie
subtitles (one event per decoder publication). The linked-text list is UI and excluded. No
deduplication. See `crates/gr-hook-plugins-core/AGENTS.md` (`vis3`) for the hook contracts.

The prototype's RPC probes (`status`, `probe`, `dumpText`, `--diag` movie-pipeline counters)
and its per-event metadata (`seq`, `obj`, `owner`, `phase`, PTS) are not ported; the plugin
emits text only.

## Checks

All seven signatures were verified statically against the shipped `anb.exe`: each matches at its
RVA and nowhere else; the foreground-slot operand reads `0x5B8`; the background creator's
`call` targets the constructor. The release DLL's shims were inspected with `dumpbin`. Not yet
verified in the running game — check the foreground/background speech (including the full
Oslo sequence and repeated captions), that startup/action labels are absent, and a cutscene's
movie subtitles.

`cargo test -p gr-hook-plugins-core --lib vis3`;
`cargo run -p xtask -- pack-plugin a-new-beginning-final-cut --release` →
`target/plugins/a-new-beginning-final-cut_x86.zip`.
