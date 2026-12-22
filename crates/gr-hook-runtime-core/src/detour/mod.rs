//! The runtime's inline-detour implementation.
//!
//! Split by concern: [`alloc`] finds executable pages a 5-byte relative jump can reach,
//! [`cave`] borrows padding inside the target's own module when there are none, [`disasm`]
//! re-emits the instructions the patch displaces, [`threads`] enumerates who has to be stopped,
//! [`mem`] performs the write onto a live code page, and [`engine`] sequences all of it into an
//! installable hook.

mod alloc;
/// Only x64 can put a detour out of rel32 reach, so only x64 ever needs a relay.
#[cfg(target_arch = "x86_64")]
mod cave;
mod disasm;
mod engine;
mod mem;
mod threads;

pub(crate) use engine::InstalledHook;
