use serde::{Deserialize, Serialize};
use specta::Type;

use crate::PluginArch;

/// A HOOK plugin embedded in a voice pack. Populated once at install from the
/// pack's root `plugin.dll`: `arch` is sniffed from the PE header, `dll_path`
/// points at the DLL extracted to disk (injection needs a real file). There is
/// no descriptor, process name, or abi — the DLL is self-sufficient and the
/// user picks the target process at session start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EmbeddedPlugin {
    /// Sniffed from the DLL's PE header at install time.
    pub arch: PluginArch,
    /// On-disk location of the extracted `.dll`, relative to the app data dir
    /// (e.g. `library/<repo>/voice-packs/<entry>/plugin.dll`).
    pub dll_path: String,
}
