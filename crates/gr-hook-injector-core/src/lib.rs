//! Shared logic for the bitness-matched sidecar injectors (`gr_hook_injector_x64.exe` /
//! `_x86.exe`). The app is x64-only, so injecting into a 32-bit game would otherwise need
//! brittle WOW64 cross-arch injection; instead the host spawns the injector whose arch
//! matches the *game*, and we do a same-arch `LoadLibrary` injection.
//!
//! The injector is intentionally thin: it checks whether the runtime DLL is already mapped in
//! the target and, if not, loads it. The runtime's `DllMain` derives the host pipe name from
//! its own pid, connects back, and reads its bootstrap config
//! (`gr_hook_ipc::HookMessage::Init`) as the first pipe line — so no shared temp file is
//! involved, and the injector never touches the pipe itself.
//!
//! The host may launch us **elevated** (through the shell's `runas` verb) when the game runs
//! as administrator. That path has no stdio, so every outcome the host must branch on is
//! carried by the process exit code: see `gr_hook_ipc::INJECTOR_EXIT_ALREADY_LOADED` and
//! `gr_hook_ipc::INJECTOR_EXIT_ACCESS_DENIED`.

mod cli;
mod error;
mod inject;
mod modules;

pub use cli::{run, run_cli, Args, InjectOutcome};
pub use error::InjectError;
pub use inject::inject;
pub use modules::is_module_loaded;
