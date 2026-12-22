use abi_stable::sabi_trait;
use abi_stable::std_types::{ROption, RResult, RStr, RVec};

use crate::{HookError, LogLevel};

/// Services the **runtime** exposes to a **plugin**, in-process, across the DLL boundary.
///
/// The plugin only ever touches the game through these primitives — the dangerous
/// machinery (detours via `retour`, memory access, the IPC pipe) lives in the runtime.
/// Addresses are plain `usize` in the target process's address space; a detour callback is
/// the plugin's own `extern "system"` fn, and the trampoline returned by
/// [`HostServices::install_detour`] is what the plugin calls to invoke the original.
#[sabi_trait]
pub trait HostServices: Send + Sync {
    /// Install an inline detour at `target`, redirecting to `detour`. Returns the
    /// trampoline address the plugin calls to reach the original function.
    fn install_detour(&self, target: usize, detour: usize) -> RResult<usize, HookError>;

    /// Base address of a loaded module by file name (e.g. `UE4.dll`), if present.
    fn module_base(&self, module: RStr<'_>) -> ROption<usize>;

    /// Scan a module for an AOB pattern (e.g. `48 8B 05 ?? ?? ?? ??`); returns the address
    /// of the first match.
    fn scan_aob(&self, module_base: usize, pattern: RStr<'_>) -> ROption<usize>;

    /// Like [`HostServices::scan_aob`] but returns every match, in ascending address order.
    /// Pattern hooks use this to try each candidate (the detour engine rejects targets that
    /// are not valid function starts).
    fn scan_aob_all(&self, module_base: usize, pattern: RStr<'_>) -> RVec<usize>;

    /// Read `len` bytes from the target's memory at `addr`.
    fn read_bytes(&self, addr: usize, len: usize) -> RResult<RVec<u8>, HookError>;

    /// Emit a detected subtitle back to the host (serialized and written to the pipe).
    fn emit_subtitle(&self, text: RStr<'_>, confidence: f32);

    /// Forward a diagnostic line to the host's `tracing` stack.
    fn log(&self, level: LogLevel, message: RStr<'_>);
}
