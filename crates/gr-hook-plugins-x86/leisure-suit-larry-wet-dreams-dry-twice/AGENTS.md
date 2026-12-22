# Leisure Suit Larry - Wet Dreams Dry Twice x86 plugin

Ports `D:\Games\GOG\Leisure Suit Larry - Wet Dreams Dry Twice\hook\dialogue_hook.js` (Frida) to
the native hook ABI. Unity 2018.4, MonoBleedingEdge (`mono-2.0-bdwgc.dll`), 32-bit. `game_id`:
`leisure-suit-larry-wet-dreams-dry-twice`.

## Capture

- `hook.rs` resolves, through `unity_mono`, `CrazyBunch.Larry.SubtitlesView
  .onDisplaySubtitleTextEvent(string id, SubtitleTextData data)` in the **`Larry`** assembly (the
  game's code is not in `Assembly-CSharp`), JIT-compiles it and detours its entry with a typed
  `extern "C"` (this, id, data) function that forwards to the trampoline.
- It is the last step before a subtitle is rendered; character speech, Pi's narration and
  descriptive lines all pass through it, so one hook covers every displayed line.
- `capture.rs` reads `SubtitleTextData.Text` at its runtime-resolved offset, strips Unity rich
  text and emits. No deduplication: a re-displayed line is emitted again. Empty lines are skipped.

## Checks

Verified against the shipped `Larry.dll` metadata (instance method, `string`/`SubtitleTextData`
parameters, `Text` field). End-to-end verified with a fake game run on the game's own
`mono-2.0-bdwgc.dll` through the real injector/runtime/pipe. Not yet verified in the retail game.
