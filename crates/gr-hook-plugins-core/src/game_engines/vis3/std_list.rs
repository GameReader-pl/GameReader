//! Bounded walk of an MSVC `std::list` from its sentinel node.
//!
//! The sentinel's `next` points at the first real node, and back at the sentinel only
//! while the list is empty — so the walk follows `next` until it returns to the
//! sentinel instead of asserting the empty-list shape.

use super::layout::{NODE_NEXT, NODE_VALUE};
use super::memory::read_ptr;
use crate::PluginHost;

/// Why a walk stopped before returning to the sentinel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListError {
    Unreadable,
    TooLong,
    SelfLoop,
}

/// Non-null node values in list order, and the reason the walk stopped early, if any.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ListWalk {
    pub values: Vec<usize>,
    pub error: Option<ListError>,
}

pub(super) fn walk(host: &PluginHost, sentinel: usize, max_nodes: usize) -> ListWalk {
    let mut walk = ListWalk::default();
    let mut node = read_ptr(host, sentinel + NODE_NEXT);
    loop {
        let Some(current) = node.filter(|&address| address != 0) else {
            walk.error = Some(ListError::Unreadable);
            return walk;
        };
        if current == sentinel {
            return walk;
        }
        if walk.values.len() == max_nodes {
            walk.error = Some(ListError::TooLong);
            return walk;
        }
        match read_ptr(host, current + NODE_VALUE) {
            Some(0) => {}
            Some(value) => walk.values.push(value),
            None => {
                walk.error = Some(ListError::Unreadable);
                return walk;
            }
        }
        node = read_ptr(host, current + NODE_NEXT);
        if node == Some(current) {
            walk.error = Some(ListError::SelfLoop);
            return walk;
        }
    }
}
