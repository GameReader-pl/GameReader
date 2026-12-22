# Dispatch x64 plugin

Ports the Frida prototype `hook.js` (v7, `D:\Games\AnkerGames\Dispatch\hook`) to the native hook ABI. Dispatch is AdHoc Studio's Unreal Engine 4.27 game; the analysed build is `Dispatch-Win64-Shipping.exe`, MD5 `843fa6c70f96f616d72d4115a6b6f412`. `manifest.json` names `dispatch`; the cdylib is `dispatch_plugin_x64`.

## Capture

Two independent sources, one emission per displayed line, no text deduplication.

- **Centre subtitles** (`hook.rs` `funnel_detour`): `ShowOnWidget(UUserWidget*, const FText&, int32 Id)` at RVA `0xD31D80`. The text is read with the shared `ue4::read_ftext` (bounded walk of the FText's text data, no history layout pinned). Unreadable texts are logged at debug level. It has two callers, which are treated differently:
  - **Direct** — `USubtitleManager::AddSubtitle(FText)` at `0xD2DF20` (Blueprint thunk `0xD328B0`, FMOD voice start `0xD39B70`). `add_detour` sets a thread-local flag around it; a line shown inside it is emitted at once.
  - **Cutscene** (`cutscene.rs`) — the Sequencer show token's `Execute` at `0xD2F260`, queued by `AdHocSubtitlesSectionTemplate::Evaluate` (`0xD2EAE0`). That `Evaluate` runs only while the sequence's status is Playing (`context+0x58 == 1`). For one playback update it queues a show token for **every** slice whose start lies in the played range, then one progress token, and the progress token only while the time is still inside the section. When an update covers several slices, each crossed slice is shown and replaced by the next before anything is drawn. Emitting on show replayed the conversation so far as a burst (session `7a0bebc9…`, e.g. 23:28:29.164–.170). So a cutscene line is held by `Id` and emitted on the first `UpdateOnWidget(widget, Id, Elapsed, Duration)` (`0xD31EE0`, sent by the progress token `0xD2F990` with the id the section holds after its shows). Swept lines never get one; held lines are bounded (`HELD`) and logged at debug level when pushed out. Nothing here depends on time or frames, only on the order of the game's own events. Lines are keyed by id (a fresh counter per show), never by text, so a genuine repeat is spoken again.
  - If `AddSubtitle` or `UpdateOnWidget` cannot be hooked, every shown line is emitted at once (the old behaviour, sweeps may repeat) with a warning: half the pair would leave one kind of line waiting forever.
- **Dispatcher portrait card** (`card.rs`): no native function receives the card text. The constructor of the native helper class `DispatchFMODMeteringDSP` runs once per card, 20–60 ms before its first frame, and arms a one-shot `CardGate`. The helper's `CheckInitialized` exec thunk runs every ~70 ms while the card is shown; while armed, it reads the calling Blueprint's local `FString` at `FFrame::Locals + 0x28` (`ue4::read_local_fstring`), and the first sentence-like line disarms the gate and is emitted with the `^word^` highlight markup removed. An arm with no card behind it waits for the next card.

All detours forward RCX, RDX, R8, R9 and RAX unchanged (each target takes at most three register arguments; checked by disassembly). `UpdateOnWidget` also takes two floats in XMM2/XMM3, so its detour is typed `(usize, usize, f32, f32)` and passes them through.

## Update survival

`build.rs` holds every game-specific anchor. The primary anchors are designed to survive recompiles:

- The funnel is a `SignatureSite`: every RIP displacement, call target, stack size and the widget vtable slot is wildcarded. The 103-token skeleton matched exactly once in the analysed image; the RVA only breaks ties. The confirmation sites (`ADD_SUBTITLE` 94 tokens, `SUBTITLE_PROGRESS` 73 tokens) are wildcarded the same way and each matched exactly once.
- The card sites are found through UE4 reflection, because their code shapes are generic (the constructor's wildcarded shape matched 5 functions and the thunk's matched 50+). `Unreal4Engine::native_function("DispatchFMODMeteringDSP", "CheckInitialized")` gives the thunk; `class_constructor` gives `InternalConstructor<T>`, and `constructor_body` follows its tail jump into the constructor (verified statically: `StaticClass()` registers `0xDED160`, which jumps to `0xDC42A0`).
- Reflection is retried for three install attempts (the engine may still be booting), then the card falls back to `PinnedSite`s (exact RVA + prologue) that only accept the analysed build.

If one source cannot be installed for this build, the other still installs and `install` succeeds with a warning; it fails only when neither works. The pinned fallbacks and the `CARD_TEXT_LOCAL` offset are the parts most likely to need re-checking after an update (the local offset depends on the Blueprint's variable layout).

## Checks

Run `cargo test -p gr-hook-plugin-dispatch` and `cargo run -p xtask -- pack-plugin dispatch --release`; import `target/plugins/dispatch_x64.zip` for live testing. Static analysis was done on the analysed build (IDA + capstone): the funnel signature's uniqueness, the three sites' register arities, `StaticClass()` → `InternalConstructor` → constructor, and the reflection offsets (`UClass` ctor stores `ClassConstructor` at +0xB0; `UFunction::Bind` writes `Func` at +0xD8). The native detours have not yet been exercised in-game.
