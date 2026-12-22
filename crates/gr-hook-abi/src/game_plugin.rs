use abi_stable::sabi_trait;
use abi_stable::std_types::RResult;

use abi_stable::std_types::{RString, RVec};

use crate::{HookError, PluginMetadata};

/// The contract every per-game plugin implements. The runtime constructs one plugin
/// instance per session (handing it a [`crate::HostServices`] handle via the root module's
/// constructor), then drives its lifecycle.
///
/// `install` locates the game's text function(s) and installs detours through the host
/// services; the detour callbacks extract text and call `emit_subtitle`. `uninstall`
/// reverses everything before the runtime unloads the plugin.
#[sabi_trait]
pub trait GamePlugin: Send {
    /// Deprecated and never called by the host; new plugins should not implement it. It
    /// stays in the trait, in this position, so the vtable of older plugins still matches.
    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            game_id: RString::new(),
            display_name: RString::new(),
            process_names: RVec::new(),
        }
    }

    /// Locate targets and install hooks. May be retried by the runtime while engine
    /// modules are still being mapped.
    fn install(&mut self) -> RResult<(), HookError>;

    /// Remove all installed hooks. Must be idempotent.
    fn uninstall(&mut self);
}
