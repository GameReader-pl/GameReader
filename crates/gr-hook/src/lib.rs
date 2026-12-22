//! Game-hook subtitle provider (host side).
//!
//! Implements [`gr_core::SubtitleProvider`] by reading subtitles directly from a running
//! game: given an installed plugin `.dll` (staged on disk at install time) plus the pid of
//! the chosen game window, it gets the generic runtime DLL into the game, hands the runtime
//! the plugin path as the first message over a named pipe, and pumps the subtitles the
//! runtime streams back into the session's [`gr_core::DetectionSink`].
//!
//! The runtime can only be bootstrapped **once** per game process, so it stays resident and
//! keeps serving sessions: the host first probes whether one is already listening and only
//! spawns the sidecar injector when nothing answers. Games running as administrator get an
//! elevated injector.
//!
//! Install/import staging (unzip a plugin package, sniff arch) lives in [`stage_plugin`];
//! all injection lives in the sidecar injector exes; this crate only orchestrates. The
//! runtime DLL and injector go through a [`PayloadPublisher`] before another process opens
//! them, so a Microsoft Store install can copy them out of `WindowsApps`. The real
//! runner is Windows-only (named pipes, process inspection); other platforms get a stub.

mod config;
mod copied_payloads;
mod in_place_payloads;
mod manifest;
mod payload_publisher;
mod provider;
mod staging;

#[cfg(windows)]
mod platform;

pub use config::HookConfig;
pub use copied_payloads::CopiedPayloads;
pub use gr_hook_ipc::HookArch;
pub use in_place_payloads::InPlacePayloads;
pub use manifest::{read_manifest, PluginManifest};
pub use payload_publisher::PayloadPublisher;
pub use provider::HookSubtitleProvider;
pub use staging::{arch_of_dll, stage_plugin, StagedPlugin};
