use std::sync::OnceLock;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};
use gr_hook_plugins_core::{declare_plugin, Plugin, PluginHost};

static HOST: OnceLock<PluginHost> = OnceLock::new();

struct ANewBeginningPlugin;

impl Plugin for ANewBeginningPlugin {
    fn new(host: HostServicesBox) -> Result<Self, HookError> {
        let _ = HOST.set(PluginHost::new(host));
        Ok(Self)
    }
}

impl GamePlugin for ANewBeginningPlugin {
    fn install(&mut self) -> RResult<(), HookError> {
        match install() {
            Ok(()) => RResult::ROk(()),
            Err(error) => RResult::RErr(error),
        }
    }

    fn uninstall(&mut self) {}
}

#[cfg(all(windows, target_arch = "x86"))]
fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    gr_hook_plugins_core::game_engines::vis3::install(host, &crate::build::ANB)
}

#[cfg(not(all(windows, target_arch = "x86")))]
fn install() -> Result<(), HookError> {
    Err(HookError::not_found(
        "A New Beginning hook requires the Windows x86 build",
    ))
}

declare_plugin!(ANewBeginningPlugin);
