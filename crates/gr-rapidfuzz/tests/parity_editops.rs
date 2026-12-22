//! Parity tests for `Editops` / `Opcodes` apply helpers — round-trip
//! reapplication: given `ops = editops(a, b)`, applying them back to `a`
//! must produce `b`.

use gr_rapidfuzz::distance::levenshtein_editops;
use gr_rapidfuzz::edit_ops::{
    editops_apply_str, editops_apply_vec, opcodes_apply_str, opcodes_apply_vec, EditOp, EditType,
    Editops, Opcode, Opcodes,
};

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

#[test]
fn levenshtein_editops_round_trip() {
    for (a, b) in [
        ("", ""),
        ("test", "test"),
        ("test", ""),
        ("", "test"),
        ("kitten", "sitting"),
        ("flaw", "lawn"),
        ("gumbo", "gambol"),
        ("lewenstein", "levenshtein"),
        ("aa", "aa"),
    ] {
        let ops = levenshtein_editops(&chars(a), &chars(b));
        let out = editops_apply_vec(&chars(a), &chars(b), &ops);
        assert_eq!(
            out.iter().collect::<String>(),
            b,
            "round-trip failed for {} -> {}",
            a,
            b
        );
    }
}

#[test]
fn editops_apply_str_round_trip() {
    let ops = levenshtein_editops(&chars("kitten"), &chars("sitting"));
    let out = editops_apply_str("kitten", "sitting", &ops);
    assert_eq!(out, "sitting");
}

#[test]
fn editops_inverse() {
    let ops = levenshtein_editops(&chars("kitten"), &chars("sitting"));
    let inv = ops.inverse();
    // Inverse should reapply to reconstruct `kitten` from `sitting`.
    let out = editops_apply_vec(&chars("sitting"), &chars("kitten"), &inv);
    assert_eq!(out.iter().collect::<String>(), "kitten");
}

#[test]
fn opcodes_round_trip() {
    let ops = levenshtein_editops(&chars("abc"), &chars("axyzbc"));
    let opcodes = Opcodes::from_editops(&ops);
    let out = opcodes_apply_vec(&chars("abc"), &chars("axyzbc"), &opcodes);
    assert_eq!(out.iter().collect::<String>(), "axyzbc");
}

#[test]
fn opcodes_apply_str_round_trip() {
    let ops = levenshtein_editops(&chars("kitten"), &chars("sitting"));
    let opcodes = Opcodes::from_editops(&ops);
    let out = opcodes_apply_str("kitten", "sitting", &opcodes);
    assert_eq!(out, "sitting");
}

#[test]
fn editops_push_extend() {
    let mut ops = Editops::new();
    ops.set_src_len(3);
    ops.set_dest_len(3);
    ops.push(EditOp::new(EditType::Replace, 0, 0));
    ops.push(EditOp::new(EditType::Insert, 1, 1));
    assert_eq!(ops.len(), 2);
}

#[test]
fn opcode_constructors() {
    let none = Opcode::none(0, 1, 0, 1);
    assert_eq!(none.edit_type, EditType::None);
    let r = Opcode::new(EditType::Replace, 0, 2, 0, 2);
    assert_eq!(r.edit_type, EditType::Replace);
}

#[test]
fn opcodes_inverse() {
    let mut oc = Opcodes::new();
    oc.push(Opcode::none(0, 1, 0, 1));
    oc.set_src_len(1);
    oc.set_dest_len(1);
    let inv = oc.inverse();
    assert_eq!(inv.src_len(), 1);
    assert_eq!(inv.dest_len(), 1);
}
