use std::sync::Arc;

use super::{read_text, ScribbleText};
use crate::test_support::{mock_host, MockState};
use crate::PluginHost;

const BASE: usize = 0x2000_0000;
const ARGS: usize = BASE;
const RECORD: usize = BASE + 0x100;
const STRING: usize = BASE + 0x200;
const REGION: usize = 0x4000;

fn put(image: &mut [u8], addr: usize, bytes: &[u8]) {
    image[addr - BASE..addr - BASE + bytes.len()].copy_from_slice(bytes);
}

fn put_usize(image: &mut [u8], addr: usize, value: usize) {
    put(image, addr, &(value as u64).to_le_bytes());
}

/// Args array → one string record whose payload pointer is `string`.
fn base_image(string: usize) -> Vec<u8> {
    let mut image = vec![0u8; REGION];
    put_usize(&mut image, ARGS, RECORD);
    put_usize(&mut image, RECORD, string);
    put(&mut image, RECORD + 0x0c, &1u32.to_le_bytes());
    image
}

fn host_with(image: Vec<u8>) -> (PluginHost, Arc<MockState>) {
    let (host, state) = mock_host();
    state.map(BASE, image);
    (host, state)
}

fn ref_string(image: &mut [u8], at: usize, text: &str) {
    put(image, at + 0x14, &(text.len() as u32).to_le_bytes());
    put(image, at + 0x18, &0x00ff_ffffu32.to_le_bytes());
    put(image, at + 0x20, text.as_bytes());
}

fn decode(image: Vec<u8>, count: i32) -> Option<ScribbleText> {
    let (host, _state) = host_with(image);
    read_text(&host, count, ARGS)
}

#[test]
fn decodes_a_reference_counted_string() {
    let mut image = base_image(STRING);
    ref_string(&mut image, STRING, "[fa_center]Hello");
    assert_eq!(
        decode(image, 2),
        Some(ScribbleText {
            raw: "[fa_center]Hello".into(),
            text: "Hello".into(),
        })
    );
}

#[test]
fn decodes_a_plain_c_string() {
    let mut image = base_image(STRING);
    put(&mut image, STRING, b"Plain\n\ttext\0");
    assert_eq!(
        decode(image, 1).map(|t| t.text),
        Some("Plain\n\ttext".into())
    );
}

#[test]
fn follows_pointer_hops_to_the_string() {
    // STRING's first byte is NUL, so it is not a C string; its first eight bytes are read
    // as a pointer to the real reference string instead.
    let hop = STRING + 0x100;
    let mut image = base_image(STRING);
    put_usize(&mut image, STRING, hop);
    ref_string(&mut image, hop, "Hopped");
    assert_eq!(decode(image, 3).map(|t| t.text), Some("Hopped".into()));
}

#[test]
fn rejects_bad_counts_and_pointers() {
    let mut image = base_image(STRING);
    ref_string(&mut image, STRING, "Hello");
    let (host, _state) = host_with(image);
    assert_eq!(read_text(&host, 0, ARGS), None);
    assert_eq!(read_text(&host, 33, ARGS), None);
    assert_eq!(read_text(&host, 1, 0x100), None);
    // Mapped args pointer whose record pointer is null.
    assert_eq!(read_text(&host, 1, ARGS + 0x400), None);
    // Unmapped args pointer.
    assert_eq!(read_text(&host, 1, 0x7000_0000), None);
}

#[test]
fn rejects_non_string_variants() {
    let mut image = base_image(STRING);
    ref_string(&mut image, STRING, "Hello");
    put(&mut image, RECORD + 0x0c, &0u32.to_le_bytes());
    assert_eq!(decode(image, 1), None);
}

#[test]
fn rejects_markup_only_text() {
    let mut image = base_image(STRING);
    ref_string(&mut image, STRING, "[fnt_default][fa_left]");
    assert_eq!(decode(image, 1), None);
}

#[test]
fn rejects_unresolvable_strings() {
    // Control characters make a C string invalid, and the follow-up hop is a null pointer.
    let mut control = base_image(STRING);
    put(&mut control, STRING, b"bad\x01text\0");
    assert_eq!(decode(control, 1), None);

    // Empty C string.
    assert_eq!(decode(base_image(STRING), 1), None);

    // Never terminates within the length cap.
    let mut endless = vec![b'a'; REGION * 4];
    put_usize(&mut endless, ARGS, RECORD);
    put_usize(&mut endless, RECORD, STRING);
    put(&mut endless, RECORD + 0x0c, &1u32.to_le_bytes());
    assert_eq!(decode(endless, 1), None);

    // Reference string with an out-of-range length falls through to the C-string path.
    let mut oversize = base_image(STRING);
    put(&mut oversize, STRING + 0x14, &9000u32.to_le_bytes());
    put(&mut oversize, STRING + 0x18, &0x00ff_ffffu32.to_le_bytes());
    assert_eq!(decode(oversize, 1), None);
}
