//! Plugin-side toolkit shared by every per-game plugin DLL.
//!
//! It provides the ergonomic [`PluginHost`] wrapper over the raw `abi_stable` host handle,
//! a [`Dedup`] helper, the [`Plugin`] constructor seam, and the [`declare_plugin`] macro
//! that emits the `abi_stable` root-module export so a plugin author only writes their
//! [`gr_hook_abi::GamePlugin`] + [`Plugin`] impls.
//!
//! Reusable game-engine adapters ([`game_engines`]: GMS2, RAGE, and the Windows-only UE4
//! ProcessEvent hook engine [`Unreal4Engine`], and Unity Mono) and text-renderer decoders
//! ([`text_renderers`]: Scribble 9.3, Unity rich text) live here too, so each per-game crate
//! stays small. [`TrampolineSlot`] is where a detour finds the original function.
//!
//! `gr_hook_abi` is re-exported so plugin crates and the macro share one version.

pub use gr_hook_abi;
pub use gr_hook_abi::{GamePlugin, HookError, HostServicesBox, LogLevel};

mod dedup;
pub mod game_engines;
mod host;
mod plugin;
#[cfg(test)]
mod test_support;
pub mod text_renderers;
mod trampoline;

pub use dedup::Dedup;
pub use game_engines::rage::RageTextProcessor;
#[cfg(windows)]
pub use game_engines::ue4::Unreal4Engine;
pub use host::PluginHost;
pub use plugin::Plugin;
pub use trampoline::TrampolineSlot;

/// Generate the `abi_stable` root-module export for a plugin type that implements
/// [`Plugin`] + [`gr_hook_abi::GamePlugin`]. Invoke exactly once at the crate root of a
/// plugin cdylib:
///
/// ```ignore
/// gr_hook_plugins_core::declare_plugin!(MyGamePlugin);
/// ```
#[macro_export]
macro_rules! declare_plugin {
    ($plugin:ty) => {
        #[::gr_hook_abi::abi_stable::export_root_module]
        pub fn __gr_hook_root_module() -> ::gr_hook_abi::HookPluginModRef {
            use ::gr_hook_abi::abi_stable::prefix_type::PrefixTypeTrait as _;
            ::gr_hook_abi::HookPluginMod {
                abi_version: ::gr_hook_abi::ABI_VERSION,
                new_plugin: __gr_hook_new_plugin,
            }
            .leak_into_prefix()
        }

        extern "C" fn __gr_hook_new_plugin(
            host: ::gr_hook_abi::HostServicesBox,
        ) -> ::gr_hook_abi::abi_stable::std_types::RResult<
            ::gr_hook_abi::GamePluginBox,
            ::gr_hook_abi::HookError,
        > {
            match <$plugin as $crate::Plugin>::new(host) {
                ::core::result::Result::Ok(plugin) => {
                    ::gr_hook_abi::abi_stable::std_types::RResult::ROk(
                        ::gr_hook_abi::GamePlugin_TO::from_value(
                            plugin,
                            ::gr_hook_abi::abi_stable::sabi_trait::TD_Opaque,
                        ),
                    )
                }
                ::core::result::Result::Err(error) => {
                    ::gr_hook_abi::abi_stable::std_types::RResult::RErr(error)
                }
            }
        }
    };
}
