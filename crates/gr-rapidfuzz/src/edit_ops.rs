//! `EditType` / `EditOp` / `Editops` / `Opcode` / `Opcodes` and the apply
//! helpers — a clean Rust translation of the C++ definitions in
//! `rapidfuzz/details/types.hpp`. The shape matches the C++ public API so the
//! parity tests in `tests/parity_editops.rs` are direct reapply round-trips.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditType {
    None,
    Replace,
    Insert,
    Delete,
}

impl fmt::Display for EditType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::Replace => "replace",
            Self::Insert => "insert",
            Self::Delete => "delete",
        })
    }
}

/// `EditOp` mirrors `rapidfuzz::EditOp` 1:1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditOp {
    pub edit_type: EditType,
    pub src_pos: usize,
    pub dest_pos: usize,
}

impl EditOp {
    #[inline]
    pub const fn new(edit_type: EditType, src_pos: usize, dest_pos: usize) -> Self {
        Self {
            edit_type,
            src_pos,
            dest_pos,
        }
    }
}

/// `Editops` — pre-order edit script between two sequences. Stores
/// `src_len` / `dest_len` alongside the operations so the alignment can be
/// applied without an external context (see C++ `Editops`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Editops {
    ops: Vec<EditOp>,
    src_len: usize,
    dest_len: usize,
}

impl Editops {
    #[inline]
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            src_len: 0,
            dest_len: 0,
        }
    }

    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ops: Vec::with_capacity(capacity),
            src_len: 0,
            dest_len: 0,
        }
    }

    #[inline]
    pub fn from_parts(ops: Vec<EditOp>, src_len: usize, dest_len: usize) -> Self {
        Self {
            ops,
            src_len,
            dest_len,
        }
    }

    #[inline]
    pub fn push(&mut self, op: EditOp) {
        self.ops.push(op);
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    #[inline]
    pub fn src_len(&self) -> usize {
        self.src_len
    }

    #[inline]
    pub fn dest_len(&self) -> usize {
        self.dest_len
    }

    #[inline]
    pub fn set_src_len(&mut self, len: usize) {
        self.src_len = len;
    }

    #[inline]
    pub fn set_dest_len(&mut self, len: usize) {
        self.dest_len = len;
    }

    #[inline]
    pub fn as_slice(&self) -> &[EditOp] {
        &self.ops
    }

    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, EditOp> {
        self.ops.iter()
    }

    /// Inverse the script — swaps src/dest and swaps Insert/Delete. Matches
    /// the C++ `Editops::inverse`.
    pub fn inverse(&self) -> Self {
        let mut inv = Self {
            ops: Vec::with_capacity(self.ops.len()),
            src_len: self.dest_len,
            dest_len: self.src_len,
        };
        for op in &self.ops {
            let kind = match op.edit_type {
                EditType::Insert => EditType::Delete,
                EditType::Delete => EditType::Insert,
                other => other,
            };
            inv.ops.push(EditOp::new(kind, op.dest_pos, op.src_pos));
        }
        inv
    }
}

/// `Opcode` — block-level edit ops (Replace/Insert/Delete span ranges of
/// src/dest). Mirrors `rapidfuzz::Opcode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Opcode {
    pub edit_type: EditType,
    pub src_begin: usize,
    pub src_end: usize,
    pub dest_begin: usize,
    pub dest_end: usize,
}

impl Opcode {
    #[inline]
    pub const fn new(
        edit_type: EditType,
        src_begin: usize,
        src_end: usize,
        dest_begin: usize,
        dest_end: usize,
    ) -> Self {
        Self {
            edit_type,
            src_begin,
            src_end,
            dest_begin,
            dest_end,
        }
    }

    #[inline]
    pub const fn none(
        src_begin: usize,
        src_end: usize,
        dest_begin: usize,
        dest_end: usize,
    ) -> Self {
        Self::new(EditType::None, src_begin, src_end, dest_begin, dest_end)
    }
}

/// `Opcodes` — block-level edit script.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opcodes {
    ops: Vec<Opcode>,
    src_len: usize,
    dest_len: usize,
}

impl Opcodes {
    #[inline]
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            src_len: 0,
            dest_len: 0,
        }
    }

    #[inline]
    pub fn from_parts(ops: Vec<Opcode>, src_len: usize, dest_len: usize) -> Self {
        Self {
            ops,
            src_len,
            dest_len,
        }
    }

    #[inline]
    pub fn push(&mut self, op: Opcode) {
        self.ops.push(op);
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    #[inline]
    pub fn src_len(&self) -> usize {
        self.src_len
    }

    #[inline]
    pub fn dest_len(&self) -> usize {
        self.dest_len
    }

    #[inline]
    pub fn set_src_len(&mut self, len: usize) {
        self.src_len = len;
    }

    #[inline]
    pub fn set_dest_len(&mut self, len: usize) {
        self.dest_len = len;
    }

    #[inline]
    pub fn as_slice(&self) -> &[Opcode] {
        &self.ops
    }

    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, Opcode> {
        self.ops.iter()
    }

    /// Inverse the script — swap src/dest ranges and Insert/Delete kinds.
    pub fn inverse(&self) -> Self {
        let mut inv = Self {
            ops: Vec::with_capacity(self.ops.len()),
            src_len: self.dest_len,
            dest_len: self.src_len,
        };
        for op in &self.ops {
            let kind = match op.edit_type {
                EditType::Insert => EditType::Delete,
                EditType::Delete => EditType::Insert,
                other => other,
            };
            inv.ops.push(Opcode::new(
                kind,
                op.dest_begin,
                op.dest_end,
                op.src_begin,
                op.src_end,
            ));
        }
        inv
    }

    /// Convert an `Editops` script into an `Opcodes` (block-level) script.
    /// Mirrors `Opcodes::Opcodes(const Editops&)` in the C++ source.
    pub fn from_editops(editops: &Editops) -> Self {
        if editops.is_empty() {
            let mut out = Self::new();
            out.set_src_len(editops.src_len());
            out.set_dest_len(editops.dest_len());
            return out;
        }
        let mut out = Self {
            ops: Vec::with_capacity(editops.len() + 2),
            src_len: 0,
            dest_len: 0,
        };
        let mut src_pos = 0usize;
        let mut dest_pos = 0usize;
        let mut idx = 0usize;
        while idx < editops.len() {
            let op = &editops.as_slice()[idx];
            if src_pos < op.src_pos || dest_pos < op.dest_pos {
                out.push(Opcode::none(src_pos, op.src_pos, dest_pos, op.dest_pos));
                src_pos = op.src_pos;
                dest_pos = op.dest_pos;
            }
            let src_begin = src_pos;
            let dest_begin = dest_pos;
            let kind = op.edit_type;
            loop {
                match kind {
                    EditType::None => {}
                    EditType::Replace => {
                        src_pos += 1;
                        dest_pos += 1;
                    }
                    EditType::Insert => dest_pos += 1,
                    EditType::Delete => src_pos += 1,
                }
                idx += 1;
                if idx >= editops.len() {
                    break;
                }
                let next = &editops.as_slice()[idx];
                if next.edit_type != kind || next.src_pos != src_pos || next.dest_pos != dest_pos {
                    break;
                }
            }
            out.push(Opcode::new(kind, src_begin, src_pos, dest_begin, dest_pos));
        }
        if src_pos < editops.src_len() || dest_pos < editops.dest_len() {
            out.push(Opcode::none(
                src_pos,
                editops.src_len(),
                dest_pos,
                editops.dest_len(),
            ));
        }
        out.set_src_len(editops.src_len());
        out.set_dest_len(editops.dest_len());
        out
    }
}

fn editops_apply_impl<T: Copy, R: FromIterator<T>>(ops: &Editops, first1: &[T], first2: &[T]) -> R {
    let len1 = first1.len();
    let len2 = first2.len();
    let mut out: Vec<T> = Vec::with_capacity(len1 + len2);
    let mut src_pos = 0usize;
    let mut dest_pos = 0usize;
    for op in ops.iter() {
        while src_pos < op.src_pos {
            out.push(first1[src_pos]);
            src_pos += 1;
            dest_pos += 1;
        }
        match op.edit_type {
            EditType::None | EditType::Replace => {
                if op.dest_pos < first2.len() {
                    out.push(first2[op.dest_pos]);
                }
                src_pos += 1;
                dest_pos += 1;
            }
            EditType::Insert => {
                if op.dest_pos < first2.len() {
                    out.push(first2[op.dest_pos]);
                }
                dest_pos += 1;
            }
            EditType::Delete => {
                src_pos += 1;
            }
        }
    }
    while src_pos < len1 {
        out.push(first1[src_pos]);
        src_pos += 1;
        dest_pos += 1;
    }
    out.truncate(dest_pos.min(out.len()));
    out.into_iter().collect()
}

fn opcodes_apply_impl<T: Copy, R: FromIterator<T>>(ops: &Opcodes, first1: &[T], first2: &[T]) -> R {
    let len1 = first1.len();
    let len2 = first2.len();
    let mut out: Vec<T> = Vec::with_capacity(len1 + len2);
    let mut dest_pos = 0usize;
    for op in ops.iter() {
        match op.edit_type {
            EditType::None => {
                let end = op.src_end.min(first1.len());
                let b = op.src_begin.min(end);
                out.extend_from_slice(&first1[b..end]);
                dest_pos += end - b;
            }
            EditType::Replace | EditType::Insert => {
                let end = op.dest_end.min(first2.len());
                let b = op.dest_begin.min(end);
                out.extend_from_slice(&first2[b..end]);
                dest_pos += end - b;
            }
            EditType::Delete => {}
        }
    }
    out.truncate(dest_pos.min(out.len()));
    out.into_iter().collect()
}

/// Reapply `editops` to reconstruct `dest` from `src1` (the script's source)
/// and `src2` (the script's destination — only the chars referenced by
/// Insert/Replace are read from it). Generic over the element type so both
/// `&[u8]` (ASCII) and `&[char]` work.
pub fn editops_apply_vec<T: Copy>(src1: &[T], src2: &[T], ops: &Editops) -> Vec<T> {
    editops_apply_impl::<T, Vec<T>>(ops, src1, src2)
}

/// Reapply `opcodes` to reconstruct `dest` from `src1` / `src2`. Block-level.
pub fn opcodes_apply_vec<T: Copy>(src1: &[T], src2: &[T], ops: &Opcodes) -> Vec<T> {
    opcodes_apply_impl::<T, Vec<T>>(ops, src1, src2)
}

/// Reapply `editops` to a `&str` source.
pub fn editops_apply_str(src1: &str, src2: &str, ops: &Editops) -> String {
    let chars1: Vec<char> = src1.chars().collect();
    let chars2: Vec<char> = src2.chars().collect();
    editops_apply_impl::<char, String>(ops, &chars1, &chars2)
}

/// Reapply `opcodes` to a `&str` source.
pub fn opcodes_apply_str(src1: &str, src2: &str, ops: &Opcodes) -> String {
    let chars1: Vec<char> = src1.chars().collect();
    let chars2: Vec<char> = src2.chars().collect();
    opcodes_apply_impl::<char, String>(ops, &chars1, &chars2)
}
