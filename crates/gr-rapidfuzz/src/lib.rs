//! `gr-rapidfuzz` — pure-Rust port of vendored RapidFuzz C++ 3.3.3.
//!
//! The crate mirrors the C++ public API shape: `distance::*` for metric
//! algorithms (each ships a free function pair + a `Cached*` struct), and
//! `fuzz::*` for the higher-level scorers (`ratio`, `partial_ratio`, the
//! `token_*` family, `WRatio`, `QRatio`). See `AGENTS.md` for the file layout.
//!
//! Scoring conventions:
//! - distance / similarity / normalized variants use the C++ convention
//!   (`size_t` / `double` 0..1 for normalised).
//! - fuzz scorers return `0.0..=100.0`.
//!
//! This crate is internal — no Tauri bindings are generated for it.

#![forbid(unsafe_code)]
#![allow(
    clippy::module_name_repetitions,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    clippy::missing_panics_doc,
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::needless_pass_by_value,
    clippy::unused_self,
    clippy::redundant_closure,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::struct_excessive_bools,
    clippy::trivially_copy_pass_by_ref,
    clippy::needless_collect,
    clippy::needless_range_loop,
    clippy::needless_late_init,
    clippy::missing_docs_in_private_items,
    clippy::items_after_statements,
    clippy::manual_let_else,
    clippy::manual_strip,
    clippy::manual_swap,
    clippy::manual_range_contains,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::manual_abs_diff,
    clippy::comparison_chain,
    clippy::useless_conversion,
    clippy::useless_vec,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::single_match,
    clippy::single_match_else,
    clippy::needless_borrow,
    clippy::needless_return,
    clippy::needless_match,
    clippy::if_not_else,
    clippy::redundant_closure_for_method_calls,
    clippy::redundant_pattern_matching,
    clippy::map_clone,
    clippy::option_map_unit_fn,
    clippy::unnecessary_wraps,
    clippy::unused_async,
    clippy::needless_arbitrary_self_type,
    clippy::unnecessary_unwrap,
    clippy::unnecessary_cast,
    clippy::needless_pass_by_ref_mut,
    clippy::wrong_self_convention,
    clippy::ptr_arg,
    clippy::only_used_in_recursion,
    clippy::needless_lifetimes,
    clippy::extra_unused_lifetimes,
    clippy::extra_unused_type_parameters,
    missing_debug_implementations,
    dead_code,
    unused_variables,
    unused_assignments,
    unused_mut
)]

pub mod common;
pub mod details;
pub mod distance;
pub mod edit_ops;
pub mod fuzz;

pub use edit_ops::{
    editops_apply_str, editops_apply_vec, opcodes_apply_str, opcodes_apply_vec, EditOp, EditType,
    Editops, Opcode, Opcodes,
};
