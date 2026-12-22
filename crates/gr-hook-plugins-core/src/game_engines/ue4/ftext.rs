//! `FText` reads without a per-history-type layout.
//!
//! An `FText` holds a `TSharedRef` to its text data at offset 0. The display string sits
//! somewhere in that object or one of its `FTextHistory` children, at an offset that differs
//! between history kinds and engine builds. Rather than pin those layouts, [`read_ftext`]
//! walks a bounded slice of the object graph and takes the first `FString` that reads as
//! real text. Strings held directly by an object come before those reached through its
//! pointers, so the text data's own string wins over one found deeper in the graph.

use super::fstring::{parse_header, read_tchars, FSTRING_SIZE};
use super::host_mem::read_ptr;
use crate::PluginHost;

/// Bytes scanned in the text-data object itself.
const ROOT_SPAN: usize = 0x80;
/// Bytes scanned in each object reached through a pointer.
const CHILD_SPAN: usize = 0x40;
/// Pointer hops followed below the text-data object.
const DEPTH: u32 = 2;
/// Candidate strings kept before the walk stops.
const MAX_CANDIDATES: usize = 60;

/// The display string of the `FText` at `ftext`, or `None` when no plausible string is
/// reachable (e.g. an empty or culture-invariant text whose data is not resident).
pub fn read_ftext(host: &PluginHost, ftext: usize) -> Option<String> {
    ftext_candidates(host, ftext).into_iter().next()
}

/// Every plausible string reachable from the `FText` at `ftext`, best guess first.
pub fn ftext_candidates(host: &PluginHost, ftext: usize) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(data) = read_ptr(host, ftext) {
        collect(host, data, DEPTH, ROOT_SPAN, &mut found);
    }
    found
}

fn collect(host: &PluginHost, root: usize, depth: u32, span: usize, found: &mut Vec<String>) {
    let Ok(block) = host.read_bytes(root, span) else {
        return;
    };
    let mut offset = 0;
    while offset + FSTRING_SIZE <= span && found.len() < MAX_CANDIDATES {
        if let Some(text) = parse_header(&block, offset)
            .and_then(|(data, num)| read_tchars(host, data, num))
            .filter(|text| is_plausible_text(text))
        {
            found.push(text);
        }
        offset += 8;
    }
    if depth == 0 {
        return;
    }
    for word in block.as_chunks::<8>().0 {
        let pointer = u64::from_le_bytes(*word) as usize;
        if pointer != 0 && found.len() < MAX_CANDIDATES {
            collect(host, pointer, depth - 1, CHILD_SPAN, found);
        }
    }
}

/// `true` for strings that look like human text rather than binary noise that happened to
/// end in a NUL: at least three Latin letters, or mostly ASCII.
pub fn is_plausible_text(text: &str) -> bool {
    let total = text.chars().count();
    if total < 2 {
        return false;
    }
    let ascii = text.chars().filter(char::is_ascii).count();
    let letters = text.chars().filter(char::is_ascii_alphabetic).count();
    letters >= 3 || ascii * 10 >= total * 3
}
