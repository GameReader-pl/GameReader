use abi_stable::StableAbi;

/// FFI-safe log severity a plugin can pass to [`crate::HostServices::log`]. The runtime
/// maps it onto `gr_hook_ipc::LogLevel` / `tracing` when forwarding to the host; kept
/// separate so the ABI crate carries no serde / IPC dependency.
#[repr(u8)]
#[derive(StableAbi, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}
