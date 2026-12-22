//! Well Dweller x64 hook plugin.

mod capture;
mod plugin;
mod sites;

#[cfg(all(windows, target_arch = "x86_64"))]
mod hook;
