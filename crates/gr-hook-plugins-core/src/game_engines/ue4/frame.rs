//! Blueprint `FFrame` access for detours on native exec thunks.
//!
//! A UFUNCTION's native thunk (`execFoo`) is called as `(UObject* Context, FFrame& Stack,
//! void* Result)`. `Stack` is the **calling** Blueprint's frame, so its `Locals` block holds
//! that Blueprint function's local variables — including text the Blueprint is about to
//! display that never passes through a native function as an argument.

use super::fstring::read_fstring;
use super::host_mem::read_ptr;
use crate::PluginHost;

/// Byte offset of `FFrame::Locals` (UE 4.2x x64: `FOutputDevice` base 0x10, then `Node`,
/// `Object`, `Code`).
pub const FFRAME_LOCALS: usize = 0x28;

/// The `FString` local variable at `local_offset` inside `frame`'s `Locals` block.
///
/// `local_offset` is the property offset of the variable in the calling Blueprint
/// function, which is specific to that function and must be found per game.
pub fn read_local_fstring(host: &PluginHost, frame: usize, local_offset: usize) -> Option<String> {
    let locals = read_ptr(host, frame.checked_add(FFRAME_LOCALS)?)?;
    read_fstring(host, locals.checked_add(local_offset)?)
}
