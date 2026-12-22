//! Loads a per-game plugin cdylib via `abi_stable`, verifies its ABI generation, and
//! constructs the plugin instance with its host-services handle.

use std::path::Path;

use gr_hook_abi::abi_stable::library::RootModule;
use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePluginBox, HookError, HookPluginModRef, HostServicesBox, ABI_VERSION};

/// Load and instantiate the plugin at `dll_path`. Returns the loaded root module (which
/// must be kept alive for the plugin's lifetime) and the constructed plugin.
pub fn load_plugin(
    dll_path: &Path,
    host: HostServicesBox,
) -> Result<(HookPluginModRef, GamePluginBox), HookError> {
    let root = HookPluginModRef::load_from_file(dll_path).map_err(|e| {
        HookError::other(format!(
            "failed to load plugin `{}`: {e}",
            dll_path.display()
        ))
    })?;

    let version = root.abi_version();
    if version != ABI_VERSION {
        return Err(HookError::other(format!(
            "plugin ABI {version} != runtime ABI {ABI_VERSION}"
        )));
    }

    match (root.new_plugin())(host) {
        RResult::ROk(plugin) => Ok((root, plugin)),
        RResult::RErr(e) => Err(e),
    }
}
