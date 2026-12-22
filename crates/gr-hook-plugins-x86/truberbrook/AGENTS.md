# Trüberbrook x86 plugin

Ports `D:\Games\GOG\Trüberbrook - A Nerd Saves the World\hook\hook.js` (Frida) to the native hook
ABI. Unity 2017.4, legacy Mono (`mono.dll`), 32-bit. `game_id`: `truberbrook`.

## Capture

- `hook.rs` detours `UnityEngine.UI.Text.set_text(string)` (assembly `UnityEngine.UI`). Every
  dialogue line reaches the screen as `AGGui.dialogText.text = line`.
- `capture.rs` compares the setter's receiver with the static `AGGui.dialogText` (assembly
  `Assembly-CSharp`, global namespace), read on every call through `MonoStaticField`. The game
  reassigns it in each scene's `AGGui.Start`, so reading it per call replaces the prototype's
  second `AGGui.Start` hook. Writes to any other label are ignored.
- Matching writes are emitted with rich text stripped, repeats included. The empty string the
  game clears the label with is skipped.
- The prototype's `Game.Update` hook (scene-switching RPC for testing) is not ported.

## Checks

Verified against the shipped `Assembly-CSharp.dll` metadata (`dialogText` is `static Text`).
End-to-end verified with a fake game on the game's own `mono.dll`, including a non-dialogue label
and label reassignment. Not yet verified in the retail game.
