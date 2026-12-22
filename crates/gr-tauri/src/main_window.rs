//! Main-window lifecycle: Linux page parking, restore, and the destroy/recreate
//! platforms. See [`controller`] for the transition and route ownership rules.

mod build;
mod controller;
mod host;
mod state;
#[cfg(test)]
mod tests;

pub use controller::{MainWindowController, NavigateRequested};

/// Label of the window declared in `tauri.conf.json`. The single owner of the
/// string — `lib.rs`'s window-event filter and the `VolumeChanged` emit target
/// both read it from here.
pub(crate) const MAIN_LABEL: &str = "main";
