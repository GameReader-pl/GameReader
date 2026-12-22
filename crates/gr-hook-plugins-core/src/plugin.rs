use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};

/// Constructor seam used by [`crate::declare_plugin`]. A plugin type implements both
/// [`Plugin`] (how to build it from its host handle) and [`GamePlugin`] (its behaviour);
/// the macro wires the rest of the `abi_stable` export boilerplate.
pub trait Plugin: GamePlugin + Sized + Send + 'static {
    /// Build the plugin from the host-services handle the runtime provides. Stash `host`
    /// and use it during [`GamePlugin::install`].
    fn new(host: HostServicesBox) -> Result<Self, HookError>;
}
