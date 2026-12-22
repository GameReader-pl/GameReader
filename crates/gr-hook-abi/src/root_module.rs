use abi_stable::library::RootModule;
use abi_stable::sabi_types::VersionStrings;
use abi_stable::std_types::{RBox, RResult};
use abi_stable::{declare_root_module_statics, package_version_strings, StableAbi};

use crate::game_plugin::GamePlugin_TO;
use crate::host_services::HostServices_TO;
use crate::HookError;

/// Owned plugin trait object as it crosses the boundary (returned by the constructor).
pub type GamePluginBox = GamePlugin_TO<'static, RBox<()>>;

/// Owned host-services trait object the runtime hands to the plugin constructor.
pub type HostServicesBox = HostServices_TO<'static, RBox<()>>;

/// The root module a plugin cdylib exports and the runtime loads via `abi_stable`.
///
/// `abi_stable` already verifies the crate's layout + declared version at load time; the
/// explicit [`HookPluginMod::abi_version`] is a coarse, fast-fail generation check the
/// runtime reads first so a stale plugin is rejected with a clear error.
#[repr(C)]
#[derive(StableAbi)]
#[sabi(kind(Prefix(prefix_ref = HookPluginModRef)))]
#[sabi(missing_field(panic))]
pub struct HookPluginMod {
    /// ABI generation; compared against [`crate::ABI_VERSION`] by the runtime.
    pub abi_version: u32,

    /// Construct the plugin, giving it its host-services handle. The plugin is expected to
    /// stash the handle and use it during `install`.
    #[sabi(last_prefix_field)]
    pub new_plugin: extern "C" fn(HostServicesBox) -> RResult<GamePluginBox, HookError>,
}

impl RootModule for HookPluginModRef {
    declare_root_module_statics! {HookPluginModRef}

    const BASE_NAME: &'static str = "gr_hook_plugin";
    const NAME: &'static str = "gr_hook_plugin";
    const VERSION_STRINGS: VersionStrings = package_version_strings!();
}
