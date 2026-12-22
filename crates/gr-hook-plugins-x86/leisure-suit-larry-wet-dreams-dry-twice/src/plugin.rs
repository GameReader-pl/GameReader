use std::sync::OnceLock;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};
use gr_hook_plugins_core::{declare_plugin, Plugin, PluginHost};

pub(super) static HOST: OnceLock<PluginHost> = OnceLock::new();

struct LarryDryTwicePlugin;

impl Plugin for LarryDryTwicePlugin {
    fn new(host: HostServicesBox) -> Result<Self, HookError> {
        let _ = HOST.set(PluginHost::new(host));
        Ok(Self)
    }
}

impl GamePlugin for LarryDryTwicePlugin {
    fn install(&mut self) -> RResult<(), HookError> {
        #[cfg(windows)]
        let result = crate::hook::install();
        #[cfg(not(windows))]
        let result = Err(HookError::not_found(
            "Leisure Suit Larry: Wet Dreams Dry Twice hook requires Windows",
        ));

        match result {
            Ok(()) => RResult::ROk(()),
            Err(error) => RResult::RErr(error),
        }
    }

    fn uninstall(&mut self) {}
}

declare_plugin!(LarryDryTwicePlugin);
