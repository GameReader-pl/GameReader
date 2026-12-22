# Leisure Suit Larry - Wet Dreams Don't Dry x86 plugin

Ports the display-event path of `D:\Games\GOG\lslwddd\hook\lsl_hook.js` (Frida) to the native hook
ABI. Unity 2018, legacy Mono (`mono.dll`), 32-bit. `game_id`:
`leisure-suit-larry-wet-dreams-dont-dry`.

## Capture

- `hook.rs` detours `CrazyBunch.Larry.SubtitleSystem.throwDisplaySubtitlesEvent(string id,
  SubtitleTextData data)` in `Assembly-CSharp`. It fires once per subtitle put on screen.
  Answer-menu text is looked up through `DialogueView.getOptionText` → `LocalisationSystem
  .GetSubtitle` and never reaches it, so unchosen answers are not emitted.
- `capture.rs` emits `SubtitleTextData.Text` with Unity rich text stripped; every call emits,
  empty lines are skipped.
- The prototype's localisation-table dumps, lookup pairing and language hooks are not ported:
  they produce no displayed lines.

## Checks

Verified against the shipped `Assembly-CSharp.dll` metadata. End-to-end verified with a fake game
on the game's own `mono.dll` through the real injector/runtime/pipe. Not yet verified in the
retail game.
