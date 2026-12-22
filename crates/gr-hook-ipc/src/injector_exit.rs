//! Sentinel process exit codes the sidecar injectors report back to the host.
//!
//! The host cannot always read the injector's stdio: when the target game runs elevated the
//! injector is launched through the shell's `runas` verb (`ShellExecuteExW`), which offers no
//! stdio redirection. The exit code is then the **only** channel, so the outcomes the host
//! must branch on are typed constants shared by both sides rather than parsed text.
//!
//! Values start at `10` deliberately: `0` is success, `1` is the injectors' generic failure,
//! and `2` is what `clap` uses for a command-line usage error.

/// The runtime DLL was already loaded in the target process; nothing was injected.
///
/// Not an error — the host reattaches to the resident runtime over the pipe instead.
pub const INJECTOR_EXIT_ALREADY_LOADED: i32 = 10;

/// `OpenProcess` on the target failed with `ERROR_ACCESS_DENIED`, i.e. the injector is not
/// privileged enough for this game. The host retries once through the elevated path.
pub const INJECTOR_EXIT_ACCESS_DENIED: i32 = 11;
