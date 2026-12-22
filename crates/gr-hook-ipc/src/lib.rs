//! Cross-process protocol shared by the host app (`gr-hook`), the sidecar injectors
//! (`gr-hook-injector-*`), and the in-game runtime (`gr-hook-runtime-*`).
//!
//! Two concerns live here, both transport-agnostic and free of any Windows / FFI code so
//! the types compile on every platform:
//!
//! - [`HookMessage`] — the newline-delimited JSON messages exchanged over the named pipe.
//!   The host sends [`HookMessage::Init`] as the first line (which plugin to load); the
//!   in-game runtime streams the rest back (subtitles, logs, status).
//! - The injector exit codes ([`INJECTOR_EXIT_ALREADY_LOADED`],
//!   [`INJECTOR_EXIT_ACCESS_DENIED`]) — the host↔injector channel that survives an elevated
//!   spawn, where no stdio is available.
//!
//! [`pipe_name`] builds the per-process pipe name both sides derive from the target pid,
//! so no shared filesystem/temp state is needed to rendezvous.

mod arch;
mod hook_message;
mod injector_exit;
mod log_level;
mod pipe;

pub use arch::HookArch;
pub use hook_message::HookMessage;
pub use injector_exit::{INJECTOR_EXIT_ACCESS_DENIED, INJECTOR_EXIT_ALREADY_LOADED};
pub use log_level::LogLevel;
pub use pipe::pipe_name;
