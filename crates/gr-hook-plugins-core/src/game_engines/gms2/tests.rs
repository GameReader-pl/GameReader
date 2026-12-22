use std::sync::Arc;

use gr_hook_abi::HookError;

use super::GameMakerFunctionIndex;
use crate::test_support::{mock_host, MockState};
use crate::PluginHost;

const BASE: usize = 0x1000_0000;
const IMAGE_SIZE: usize = 0x3000;
const TABLE_RVA: usize = 0x200;
const PE_OFFSET: usize = 0x80;
const OBJECT_NAME_RVA: usize = 0x2000;
const SCRIPT_NAME_RVA: usize = 0x2100;

fn put(image: &mut [u8], at: usize, bytes: &[u8]) {
    image[at..at + bytes.len()].copy_from_slice(bytes);
}

/// `lea rax, [rip+disp]` at `rva` pointing at the NUL-terminated name stored at `name_rva`.
fn lea_name(image: &mut [u8], rva: usize, name_rva: usize) {
    let disp = name_rva as i64 - (rva as i64 + 7);
    put(image, rva, &[0x48, 0x8d, 0x05]);
    put(image, rva + 3, &(disp as i32).to_le_bytes());
}

fn set_table(image: &mut [u8], entries: &[(u32, u32)]) {
    for (i, (begin, end)) in entries.iter().enumerate() {
        put(image, TABLE_RVA + i * 12, &begin.to_le_bytes());
        put(image, TABLE_RVA + i * 12 + 4, &end.to_le_bytes());
    }
    let directory = PE_OFFSET + 0xa0;
    put(image, directory, &(TABLE_RVA as u32).to_le_bytes());
    let size = (entries.len() * 12) as u32;
    put(image, directory + 4, &size.to_le_bytes());
}

/// Valid PE32+ with four functions: an object event, two `scribble` scripts, and one
/// nameless function.
fn image() -> Vec<u8> {
    let mut image = vec![0u8; IMAGE_SIZE];
    put(&mut image, 0, b"MZ");
    put(&mut image, 0x3c, &(PE_OFFSET as u32).to_le_bytes());
    put(&mut image, PE_OFFSET, b"PE\0\0");
    put(&mut image, PE_OFFSET + 0x18, &[0x0b, 0x02]);
    set_table(
        &mut image,
        &[
            (0x1000, 0x1100),
            (0x1100, 0x1200),
            (0x1200, 0x1300),
            (0x1300, 0x1400),
        ],
    );
    put(
        &mut image,
        OBJECT_NAME_RVA,
        b"gml_Object_o_TextBox_Alarm_0\0",
    );
    put(&mut image, SCRIPT_NAME_RVA, b"gml_Script_scribble\0");
    lea_name(&mut image, 0x1010, OBJECT_NAME_RVA);
    lea_name(&mut image, 0x1110, SCRIPT_NAME_RVA);
    lea_name(&mut image, 0x1210, SCRIPT_NAME_RVA);
    image
}

fn host_with(image: Vec<u8>) -> (PluginHost, Arc<MockState>) {
    let (host, state) = mock_host();
    state.map(BASE, image);
    (host, state)
}

fn load(image: Vec<u8>) -> (PluginHost, Result<GameMakerFunctionIndex, HookError>) {
    let (host, _state) = host_with(image);
    let result = GameMakerFunctionIndex::load(&host, BASE);
    (host, result)
}

#[test]
fn resolves_functions_and_names() {
    let (host, index) = load(image());
    let index = index.expect("load");
    assert_eq!(index.function_start(0x1050), Some(0x1000));
    assert_eq!(index.function_start(0x10ff), Some(0x1000));
    assert_eq!(index.function_start(0x1400), None);
    assert_eq!(index.function_start(0x0100), None);
    assert_eq!(
        index.function_name(&host, 0x1000).as_deref(),
        Some("gml_Object_o_TextBox_Alarm_0")
    );
    assert_eq!(
        index.function_name(&host, 0x1100).as_deref(),
        Some("gml_Script_scribble")
    );
    assert_eq!(index.function_name(&host, 0x1300), None);
    assert_eq!(index.function_name(&host, 0x1050), None);
}

#[test]
fn unique_lookup_rejects_ambiguous_and_missing_names() {
    let (host, index) = load(image());
    let index = index.expect("load");
    // Two functions carry `gml_Script_scribble`.
    assert_eq!(
        index.find_unique_function_named(&host, "gml_Script_scribble"),
        None
    );
    assert_eq!(
        index.find_unique_function_named(&host, "gml_Object_o_TextBox_Alarm_0"),
        Some(0x1000)
    );
    assert_eq!(
        index.find_unique_function_named(&host, "gml_Script_absent"),
        None
    );
}

#[test]
fn name_reference_skips_unreadable_and_unnamed_targets() {
    let mut image = image();
    // A script reference first, then an unterminated target, a bad-UTF-8 target, an
    // out-of-image target, and finally an object reference that wins.
    lea_name(&mut image, 0x1300, SCRIPT_NAME_RVA);
    put(&mut image, 0x2200, &[b'x'; 96]);
    lea_name(&mut image, 0x1310, 0x2200);
    put(&mut image, 0x2300, &[0xff, 0xfe, 0]);
    lea_name(&mut image, 0x1320, 0x2300);
    lea_name(&mut image, 0x1330, 0x9000);
    lea_name(&mut image, 0x1340, OBJECT_NAME_RVA);
    let (host, index) = load(image);
    let index = index.expect("load");
    assert_eq!(
        index.function_name(&host, 0x1300).as_deref(),
        Some("gml_Object_o_TextBox_Alarm_0")
    );
}

#[test]
fn load_rejects_malformed_images() {
    let mut no_mz = image();
    no_mz[0] = 0;
    assert!(load(no_mz).1.is_err());

    let mut far_pe = image();
    put(&mut far_pe, 0x3c, &0x2000u32.to_le_bytes());
    assert!(load(far_pe).1.is_err());

    let mut no_pe = image();
    put(&mut no_pe, PE_OFFSET, b"XX\0\0");
    assert!(load(no_pe).1.is_err());

    let mut pe32 = image();
    put(&mut pe32, PE_OFFSET + 0x18, &[0x0b, 0x01]);
    assert!(load(pe32).1.is_err());

    let mut empty_table = image();
    set_table(&mut empty_table, &[]);
    assert!(load(empty_table).1.is_err());

    let mut ragged = image();
    put(&mut ragged, PE_OFFSET + 0xa0 + 4, &13u32.to_le_bytes());
    assert!(load(ragged).1.is_err());

    let mut unsorted = image();
    set_table(&mut unsorted, &[(0x1100, 0x1200), (0x1000, 0x1100)]);
    assert!(load(unsorted).1.is_err());

    let mut all_empty_ranges = image();
    set_table(&mut all_empty_ranges, &[(0x1100, 0x1100)]);
    assert!(load(all_empty_ranges).1.is_err());
}

#[test]
fn load_fails_when_memory_is_unreadable() {
    let (host, _state) = mock_host();
    assert!(GameMakerFunctionIndex::load(&host, BASE).is_err());

    // Header readable but the exception table points outside the mapped image.
    let mut image = image();
    put(&mut image, PE_OFFSET + 0xa0, &0x8000u32.to_le_bytes());
    assert!(load(image).1.is_err());
}
