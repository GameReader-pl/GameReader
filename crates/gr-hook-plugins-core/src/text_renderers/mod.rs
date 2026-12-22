//! Reusable in-game text-renderer decoders shared by per-game hook plugins.
//!
//! A text renderer is a library a game embeds to draw text (independent of its engine);
//! each module here reads a renderer's call arguments and yields the displayed string.

pub mod scribble93;
pub mod unity_rich_text;
