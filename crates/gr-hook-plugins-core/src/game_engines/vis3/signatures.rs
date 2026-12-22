//! Code signatures of the Visionaire Studio 3.7.1 player's text and movie functions.
//!
//! Each matched exactly once in the analysed player; shorter prologues were ambiguous.

/// Show-text gate sequence; `mov ecx, [ebx + slot]` puts the foreground-slot
/// displacement at [`FOREGROUND_SLOT_OPERAND`].
pub(super) const FOREGROUND_SLOT_CONTEXT: &str = "8B 8B ?? ?? ?? ?? 68 11 02 00 00 E8 ?? ?? ?? ?? 84 C0 74 ?? 8B 4B 58 8D 54 24 ?? 52 E8 ?? ?? ?? ?? 8B 8B ?? ?? ?? ?? 6A 01 51 68 DD 01 00 00 8B C8 C6 84 24 ?? ?? ?? ?? 04 E8 ?? ?? ?? ??";
pub(super) const FOREGROUND_SLOT_OPERAND: usize = 2;

/// Show-text entry: `thiscall`, ECX = game, five stack arguments, `retn 0x14`.
pub(super) const SHOW_TEXT: &str = "6A FF 68 ?? ?? ?? ?? 64 A1 ?? ?? ?? ?? 50 81 EC 98 00 00 00 53 55 56 57 A1 ?? ?? ?? ?? 33 C4 50 8D 84 24 AC 00 00 00 64 A3 00 00 00 00 8B D9 89 5C 24 14 33 ED 89 6C 24 18 39 AC 24 C0 00 00 00";

/// Text line-list rebuild entry: `thiscall`, ECX = text, no stack arguments, plain `ret`.
pub(super) const UPDATE_TEXT: &str =
    "55 8B EC 83 E4 F8 6A FF 68 ?? ?? ?? ?? 64 A1 ?? ?? ?? ?? 50 83 EC 64 53";

/// `THText` constructor entry: `thiscall`, ECX = new text, nine stack arguments, `retn 0x24`.
pub(super) const CONSTRUCT_TEXT: &str = "6A FF 68 ?? ?? ?? ?? 64 A1 ?? ?? ?? ?? 50 51 56 A1 ?? ?? ?? ?? 33 C4 50 8D 44 24 0C 64 A3 00 00 00 00 8B F1 89 74 24 08 8B 44 24 3C 8B 4C 24 38 8B 54 24 34 50 8B 44 24 34 51 8B 4C 24 34 52 8B 54 24 34 50 8B 44 24 34";

/// The background-list creator's `call` to the constructor; the linked-UI creator's call
/// differs and is never captured.
pub(super) const BACKGROUND_CONSTRUCT_CALL: &str =
    "E8 ?? ?? ?? ?? EB 02 33 C0 F6 44 24 18 01 89 44 24 14 C7 84 24 AC 00 00 00 00 00 00 00";

/// Movie subtitle display selector entry: EAX = player, no stack arguments.
pub(super) const MOVIE_SELECTOR: &str = "51 56 8B F0 8B 86 2C C0 1B 00 8D 0C C5 00 00 00 00 2B C8";

/// Decoder publication: `push [edi+...]; call SDL_LockMutex` with EDI = player,
/// ESI = finished record, before the queued count is incremented.
pub(super) const MOVIE_PUBLISH: &str = "8B 87 B4 BE 1B 00 50 E8 ?? ?? ?? ?? 8B 8F B4 BE 1B 00 FF 87 A8 BE 1B 00 51 E8 ?? ?? ?? ?? 83 C4 08";
/// The publication's `SDL_LockMutex` call returns here, relative to the signature.
pub(super) const MOVIE_PUBLISH_RETURN: usize = 12;
