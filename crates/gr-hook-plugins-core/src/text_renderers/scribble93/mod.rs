//! Scribble 9.3 (GameMaker text library) call decoding.
//!
//! The `scribble` entry takes `(self, result, other, count, raw_args)`: `raw_args` points
//! at an array of variant records whose first element carries the text. This module reads
//! that record through the host's guarded memory service and strips Scribble's `[tag]`
//! markup. Which call sites matter and how repeats are suppressed stay game policy.

mod arguments;
mod markup;
mod memory;
mod string;
#[cfg(test)]
mod tests;

pub use arguments::{read_text, ScribbleText};
pub use markup::strip_markup;

/// Retained GML name of the Scribble entry function in a YYC build.
pub const ENTRY_FUNCTION_NAME: &str = "gml_Script_scribble";
