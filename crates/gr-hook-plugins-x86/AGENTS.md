# gr-hook-plugins-x86

32-bit (`i686-pc-windows-msvc`) game hook plugins. `xtask pack-plugin <game_id>` discovers every
crate here by its `manifest.json` and builds it for the x86 triple, producing
`target/plugins/<game_id>_x86.zip`. Crates still compile for the x64 host so the workspace builds
and lints as a whole; only the x86 artifact is shipped.

| Crate | Game | Engine | Hook |
|---|---|---|---|
| `leisure-suit-larry-wet-dreams-dry-twice` | Leisure Suit Larry - Wet Dreams Dry Twice | Unity 2018.4, MonoBleedingEdge | `SubtitlesView.onDisplaySubtitleTextEvent` |
| `leisure-suit-larry-wet-dreams-dont-dry` | Leisure Suit Larry - Wet Dreams Don't Dry | Unity 2018, legacy `mono.dll` | `SubtitleSystem.throwDisplaySubtitlesEvent` |
| `truberbrook` | Trüberbrook | Unity 2017.4, legacy `mono.dll` | `UnityEngine.UI.Text.set_text`, filtered to `AGGui.dialogText` |
| `a-new-beginning-final-cut` | A New Beginning - Final Cut | Visionaire Studio 3.7.1 | Text show/update/constructor entries + movie subtitle selector and `SDL_LockMutex` |

The Unity games build on `gr_hook_plugins_core::game_engines::unity_mono`, A New Beginning on
`game_engines::vis3`; see each crate's `AGENTS.md`.
