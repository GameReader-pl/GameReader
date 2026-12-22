# Forever Ago x64 plugin

Ports `D:\Games\FitGirl\Forever Ago\hook\czytaj_dialogi.js` (Frida) to the native hook ABI.
Unity, MonoBleedingEdge (`mono-2.0-bdwgc.dll`), 64-bit, PixelCrushers Dialogue System. `game_id`:
`forever-ago`.

## Capture

- `hook.rs` detours `PixelCrushers.DialogueSystem.ConversationView.StartSubtitle(Subtitle, bool,
  bool)` in `Assembly-CSharp-firstpass`, the earliest funnel every conversation line passes (the
  prototype measured `StandardDialogueUI.ShowSubtitle`, `StandardUISubtitlePanel.ShowSubtitle`
  and `.SetContent` firing for the same lines, so they are not hooked). The two `bool`s are
  forwarded as whole registers.
- `capture.rs` reads `Subtitle.formattedText` → `FormattedText.<text>k__BackingField` (the
  parsed text, Dialogue System markup already resolved), strips Unity rich text and emits.
  Every call emits; sequencer-only (`{{empty}}`) and conversation-start entries have no text
  and are skipped.
- Response menus and alerts are not emitted: menu options are not spoken lines, and the game
  never calls `ShowAlert`. Barks are not used by this game.

## Checks

Verified against the shipped `Assembly-CSharp-firstpass.dll` metadata. End-to-end verified with a
fake game on the game's own `mono-2.0-bdwgc.dll` through the real injector/runtime/pipe. Not yet
verified in the retail game. The game sets the `RUNASADMIN` compatibility flag, so injecting into
it prompts for elevation once per game launch (see `gr-hook`'s elevation handling).
