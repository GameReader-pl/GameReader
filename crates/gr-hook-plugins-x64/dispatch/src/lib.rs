//! Dispatch (AdHoc Studio, Unreal Engine 4.27) x64 hook plugin.

mod build;
mod card;
mod cutscene;
mod plugin;

#[cfg(all(windows, target_arch = "x86_64"))]
mod hook;
