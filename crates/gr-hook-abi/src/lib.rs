//! The stable contract between the generic in-game **runtime** and the per-game **plugin**
//! DLLs, built on [`abi_stable`] so a plugin compiled independently can be loaded and
//! called safely across the DLL boundary, with layout + version checks at load time.
//!
//! Two `#[sabi_trait]` interfaces meet here:
//! - [`HostServices`] — what the runtime exposes to a plugin (detours, memory, scanning,
//!   `emit_subtitle`, logging).
//! - [`GamePlugin`] — what each plugin implements (install, uninstall; `metadata` is optional and unused).
//!
//! [`HookPluginMod`] is the versioned root module a plugin cdylib exports and the runtime
//! loads. `abi_stable` is re-exported so the runtime and plugin crates share one version.

// `abi_stable` 0.11's `sabi_trait` macro emits `impl`s inside an anonymous const, which
// recent rustc flags as `non_local_definitions`. It is macro-internal noise we can't fix
// here; silence it crate-wide.
#![allow(non_local_definitions)]

pub use abi_stable;

mod error;
mod game_plugin;
mod host_services;
mod log_level;
mod metadata;
mod root_module;

pub use error::HookError;
pub use game_plugin::{GamePlugin, GamePlugin_TO};
pub use host_services::{HostServices, HostServices_TO};
pub use log_level::LogLevel;
pub use metadata::PluginMetadata;
pub use root_module::{GamePluginBox, HookPluginMod, HookPluginModRef, HostServicesBox};

/// ABI generation of this contract. Bump on any breaking change to the traits / root
/// module so the runtime rejects stale plugins with a clear error rather than UB.
///
/// v2: added [`HostServices::scan_aob_all`].
///
/// `GamePlugin::metadata` became an optional method without changing the vtable layout,
/// so plugins built before that change still load: keep the method (and its position) in
/// the trait until the next real ABI break.
pub const ABI_VERSION: u32 = 2;
