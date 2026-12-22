use abi_stable::std_types::{RString, RVec};
use abi_stable::StableAbi;

/// Legacy self-description from [`crate::GamePlugin::metadata`]. **Deprecated and unused:**
/// the host never reads it (the process is picked per session). It is kept only so the
/// vtable layout, and therefore plugins built against it, stay valid.
#[repr(C)]
#[derive(StableAbi, Debug, Clone, PartialEq, Eq)]
pub struct PluginMetadata {
    /// Stable identifier matching the voice pack's `game_id` and the zip manifest.
    pub game_id: RString,
    /// Human-readable name for logs / UI.
    pub display_name: RString,
    /// Executable image names this plugin targets, e.g. `RDR2.exe`.
    pub process_names: RVec<RString>,
}
