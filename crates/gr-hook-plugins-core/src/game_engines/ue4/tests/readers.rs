//! The host-backed FString / FText / FFrame readers and the pinned-site resolver, against
//! synthetic memory served by `mock_host`.

use crate::game_engines::ue4::{
    ftext_candidates, is_plausible_text, read_fstring, read_ftext, read_local_fstring, PinnedSite,
    FFRAME_LOCALS,
};
use crate::test_support::mock_host;

/// UTF-16LE bytes of `text` plus the NUL terminator.
fn tchars(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// An `FString` header `{Data, Num, Max}` for a string of `num` units at `data`.
fn header(data: usize, num: i32) -> Vec<u8> {
    let mut bytes = (data as u64).to_le_bytes().to_vec();
    bytes.extend(num.to_le_bytes());
    bytes.extend(num.to_le_bytes());
    bytes
}

fn units(text: &str) -> i32 {
    text.encode_utf16().count() as i32 + 1
}

/// `bytes` placed at `offset` inside a zeroed block of `len` bytes.
fn block(len: usize, parts: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0; len];
    for (offset, bytes) in parts {
        out[*offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    out
}

#[test]
fn fstring_requires_a_terminated_bounded_run() {
    let (host, state) = mock_host();
    state.map(0x1_0000, tchars("Hello there"));
    state.map(0x2_0000, header(0x1_0000, units("Hello there")));
    state.map(0x3_0000, header(0x1_0000, 4)); // no NUL at unit 3
    state.map(0x4_0000, header(0x1_0000, 1)); // empty
    state.map(0x5_0000, header(0, 8)); // null data
    state.map(0x6_0000, header(0x1_0000, 5000)); // over the cap

    assert_eq!(
        read_fstring(&host, 0x2_0000).as_deref(),
        Some("Hello there")
    );
    for addr in [0x3_0000, 0x4_0000, 0x5_0000, 0x6_0000, 0x7_0000] {
        assert_eq!(read_fstring(&host, addr), None, "{addr:#x}");
    }
}

#[test]
fn ftext_prefers_the_text_data_string_over_deeper_ones() {
    let (host, state) = mock_host();
    let shown = "Copy that, heading out.";
    let deep = "Source string key";
    state.map(0xA_0000, tchars(shown));
    state.map(0xB_0000, tchars(deep));
    // History child holding a different string.
    state.map(
        0xC_0000,
        block(0x40, &[(0x08, header(0xB_0000, units(deep)))]),
    );
    // Text data: a pointer to the child first, then its own display string.
    state.map(
        0xD_0000,
        block(
            0x80,
            &[
                (0x00, 0xC_0000u64.to_le_bytes().to_vec()),
                (0x20, header(0xA_0000, units(shown))),
            ],
        ),
    );
    // FText { TSharedRef { Object, Controller } }.
    state.map(0xE_0000, 0xD_0000u64.to_le_bytes().to_vec());

    assert_eq!(read_ftext(&host, 0xE_0000).as_deref(), Some(shown));
    assert_eq!(ftext_candidates(&host, 0xE_0000), vec![shown, deep]);
}

#[test]
fn ftext_finds_a_string_one_hop_down_and_survives_dangling_pointers() {
    let (host, state) = mock_host();
    let shown = "Robert, you there?";
    state.map(0xA_0000, tchars(shown));
    state.map(
        0xC_0000,
        block(0x40, &[(0x10, header(0xA_0000, units(shown)))]),
    );
    state.map(
        0xD_0000,
        block(
            0x80,
            &[
                (0x00, 0xDEAD_0000u64.to_le_bytes().to_vec()),
                (0x08, 0xC_0000u64.to_le_bytes().to_vec()),
            ],
        ),
    );
    state.map(0xE_0000, 0xD_0000u64.to_le_bytes().to_vec());

    assert_eq!(read_ftext(&host, 0xE_0000).as_deref(), Some(shown));
    assert_eq!(read_ftext(&host, 0xF_0000), None);
    state.map(0xF_0000, vec![0; 8]);
    assert_eq!(read_ftext(&host, 0xF_0000), None);
}

#[test]
fn plausibility_rejects_binary_noise() {
    assert!(is_plausible_text("Hi there"));
    assert!(is_plausible_text("42!"));
    assert!(is_plausible_text("Zażółć gęślą"));
    assert!(!is_plausible_text("x"));
    assert!(!is_plausible_text("\u{4e00}\u{4e01}\u{4e02}\u{4e03}"));
}

#[test]
fn frame_local_reads_through_the_locals_block() {
    let (host, state) = mock_host();
    let line = "Hold ^position^ at the bridge.";
    state.map(0xA_0000, tchars(line));
    state.map(
        0xB_0000,
        block(0x40, &[(0x28, header(0xA_0000, units(line)))]),
    );
    state.map(
        0xC_0000,
        block(0x30, &[(FFRAME_LOCALS, 0xB_0000u64.to_le_bytes().to_vec())]),
    );
    state.map(0xD_0000, vec![0; 0x30]);

    assert_eq!(
        read_local_fstring(&host, 0xC_0000, 0x28).as_deref(),
        Some(line)
    );
    assert_eq!(read_local_fstring(&host, 0xD_0000, 0x28), None);
    assert_eq!(read_local_fstring(&host, usize::MAX, 0x28), None);
}

#[test]
fn pinned_site_resolves_only_on_the_expected_bytes() {
    let (host, state) = mock_host();
    state.map(0x40_1000, vec![0x40, 0x53, 0x56, 0x57]);
    let site = |prologue| PinnedSite {
        label: "funnel",
        rva: 0x1000,
        prologue,
    };

    assert_eq!(
        site(&[0x40, 0x53, 0x56]).resolve(&host, 0x40_0000).unwrap(),
        0x40_1000
    );
    let err = site(&[0x48, 0x89]).resolve(&host, 0x40_0000).unwrap_err();
    assert!(
        err.to_string().contains("expected 48 89, found 40 53"),
        "{err}"
    );
    assert!(site(&[0x40]).resolve(&host, 0x50_0000).is_err());
}
