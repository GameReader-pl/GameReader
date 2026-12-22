//! Visionaire Studio 3 (x86 player) subtitle capture.
//!
//! Visionaire games ship the engine's prebuilt player, so everything here — code
//! signatures, object layouts, ownership rules, movie-subtitle handling and the detours —
//! is engine knowledge shared across games. A game plugin supplies only a [`Vis3Build`]:
//! its executable's name, expected code RVAs and two global pointers.
//!
//! Captured sources:
//! - **In-game speech** has two native owners, the game's foreground text slot and its
//!   background text list. The linked-text list owns UI and is never read. Foreground
//!   texts are read when the show function returns, background texts when their
//!   constructor returns to the background creator, and later line rebuilds of a
//!   speech-owned text are emitted as they complete.
//! - **Movie subtitles** are one owned packet per decoder publication, emitted once when
//!   the display selector shows it (see `movie`).
//!
//! Nothing is deduplicated: identical lines shown again are emitted again.
//!
//! Only verified on Visionaire 3.7.1 (A New Beginning - Final Cut). Matching signatures do
//! not prove the object layouts in `layout` hold for another player build.

// Without the x86 hooks the resolved state has no consumer outside tests.
#![cfg_attr(not(all(windows, target_arch = "x86")), allow(dead_code))]

mod ass;
mod build;
mod capture;
mod cues;
mod layout;
mod memory;
mod movie;
mod owners;
mod resolve;
mod signatures;
mod sites;
mod std_list;
#[cfg(test)]
mod tests;
mod text;

#[cfg(all(windows, target_arch = "x86"))]
mod hooks;

pub use build::{SiteRvas, Vis3Build};
#[cfg(all(windows, target_arch = "x86"))]
pub use hooks::install;
