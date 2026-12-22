//! The generic in-game runtime engine, shared by the x64 and x86 runtime cdylibs.
//!
//! It contains *no game-specific logic*. After injection it: connects the pipe back to the
//! host (name derived from its own pid), reads the host's [`gr_hook_ipc::HookMessage::Init`]
//! first line, loads the named per-game plugin cdylib via `abi_stable`, hands it a
//! [`gr_hook_abi::HostServices`] handle backed by the detour engine / scanner / memory reader
//! here, and drives `install`. Subtitles the plugin extracts flow back over the pipe as
//! [`gr_hook_ipc::HookMessage`]s.
//!
//! It then **keeps serving sessions**: when the host stops a session and closes the pipe, the
//! runtime waits for the next one and reattaches, reusing the plugin and the hooks it already
//! installed. Injection can bootstrap us only once per process, so a resident runtime that
//! could not be reattached to would strand the game until it was relaunched.
//!
//! The thin cdylib shims (`gr-hook-runtime-x64` / `-x86`) only forward `DllMain` to
//! [`dllmain`]; all logic lives here so it is written and tested once.

mod detour;
mod detours;
mod diag;
mod host;
mod init;
mod memory;
mod modules;
mod pipe_client;
mod pipe_connect;
mod pipe_read;
mod plugin_loader;
mod plugin_slot;
mod scanner;
mod session_loop;

pub use init::{bootstrap, dllmain};
