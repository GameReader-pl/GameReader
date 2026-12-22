//! Hogwarts Legacy hook targets. Ported from the vuxify reference
//! (`vuxhook-dll-x64/src/games/hogwarts_legacy/offsets.rs`).

/// UFunction (class, function) pairs whose ProcessEvent calls carry subtitle text.
pub(super) const TARGET_UFUNCTIONS: &[(&str, &str)] = &[
    ("UI_BP_Subtitle_C", "BPAddSubtitleEvent"),
    ("Subtitles", "BPAddSubtitleEvent"),
];

/// Offset of the FString text parameter inside the `BPAddSubtitleEvent` parms buffer.
pub(super) const TEXT_OFFSET: usize = 0x50;
