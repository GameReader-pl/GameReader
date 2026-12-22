use std::sync::OnceLock;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};
use gr_hook_plugins_core::{declare_plugin, Plugin, PluginHost};

pub(super) static HOST: OnceLock<PluginHost> = OnceLock::new();

struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn new(host: HostServicesBox) -> Result<Self, HookError> {
        let _ = HOST.set(PluginHost::new(host));
        Ok(Self)
    }
}

impl GamePlugin for DispatchPlugin {
    fn install(&mut self) -> RResult<(), HookError> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        let result = crate::hook::install();
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        let result = Err(HookError::not_found("Dispatch hook requires Windows x64"));

        match result {
            Ok(()) => RResult::ROk(()),
            Err(error) => RResult::RErr(error),
        }
    }

    fn uninstall(&mut self) {}
}

declare_plugin!(DispatchPlugin);
