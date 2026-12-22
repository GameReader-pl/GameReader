//! App self-update flow, free of Tauri, OS and network code.
//!
//! [`AppUpdater`] drives one [`gr_core::UpdateSource`] through check, download
//! and install, and publishes every step to a [`gr_core::UpdateStatusSink`].

mod progress;
mod status_cell;
mod updater;

pub use updater::{AppUpdater, AppUpdaterDeps, CheckTrigger};

#[cfg(test)]
mod tests;
