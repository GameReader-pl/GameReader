use std::path::PathBuf;
use std::sync::Arc;

use gr_hook_ipc::HookArch;

use crate::payload_publisher::PayloadPublisher;

/// Everything the hook provider needs to target a game, supplied by the composition root
/// from the selected installed plugin (a ready `.dll` on disk) plus the pid of the game
/// window the user chose as the capture target.
#[derive(Debug, Clone)]
pub struct HookConfig {
    /// The installed plugin `.dll` on disk (absolute), loaded by the injected runtime.
    pub plugin_dll: PathBuf,
    /// The plugin's architecture (sniffed at install), selecting the runtime DLL + injector.
    pub arch: HookArch,
    /// Process id of the game to inject into — the owner of the chosen capture window.
    pub pid: u32,
    /// A human label (the voice pack's name), echoed to the runtime for log
    /// correlation / subtitle tagging. Not an identity.
    pub label: String,
    /// Directory holding `gr_hook_runtime_x64.dll` / `gr_hook_runtime_x86.dll`.
    pub runtime_dir: PathBuf,
    /// Directory holding `gr_hook_injector_x64.exe` / `gr_hook_injector_x86.exe`.
    pub injector_dir: PathBuf,
    /// Makes the runtime and injector loadable by the game and by an elevated
    /// injector — in place for a classic install, copied out of the package for a
    /// Microsoft Store one. See [`PayloadPublisher`].
    pub payloads: Arc<dyn PayloadPublisher>,
}
