//! Where Dispatch's subtitle sources live.
//!
//! Reverse-engineered on `Dispatch-Win64-Shipping.exe`, MD5
//! `843fa6c70f96f616d72d4115a6b6f412`. RVAs are relative to the module base (the image is
//! ASLR-relocated). Only the pinned fallbacks are tied to that build; the primary anchors
//! are a wildcarded signature and UE4 reflection names, which a recompile keeps.
#![cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]

use gr_hook_plugins_core::game_engines::ue4::{PinnedSite, SignatureSite};

pub(super) const MODULE: &str = "Dispatch-Win64-Shipping.exe";

/// Top- and bottom-centre subtitles: `void ShowOnWidget(UUserWidget*, const FText&, int32
/// Id)`, called once per displayed line by AddSubtitle and by the subtitle queue.
///
/// Every RIP displacement, call target, stack-frame size and the widget vtable slot is
/// wildcarded; the remaining instruction skeleton is unique in the image.
pub(super) const SUBTITLE_FUNNEL: SignatureSite = SignatureSite {
    label: "Dispatch subtitle funnel",
    signature: "40 53 56 57 48 81 EC ?? ?? ?? ?? 48 8B 05 ?? ?? ?? ?? 48 33 C4 \
                48 89 84 24 ?? ?? ?? ?? 48 8B F9 41 8B D8 48 8D 4C 24 ?? 48 8B F2 \
                E8 ?? ?? ?? ?? 48 8B D6 48 8D 4C 24 ?? E8 ?? ?? ?? ?? 48 8B 15 ?? ?? ?? ?? \
                48 8B CF 89 9C 24 ?? ?? ?? ?? 48 8B 1F E8 ?? ?? ?? ?? 48 8B D0 \
                4C 8D 44 24 ?? 48 8B CF FF 93 ?? ?? ?? ??",
    rva_hint: 0xD3_1D80,
};

/// `int32 USubtitleManager::AddSubtitle(FText)`: the direct path (Blueprint
/// `AddSubtitle` thunk and the FMOD voice-start callback). A `ShowOnWidget` inside it is
/// on screen at once. The other caller, the Sequencer track's show token, inlines its own
/// copy of this body, so it never passes through here.
///
/// Every RIP displacement, call target, stack size, branch and member offset is
/// wildcarded; the skeleton matched once in the analysed image.
pub(super) const ADD_SUBTITLE: SignatureSite = SignatureSite {
    label: "Dispatch AddSubtitle",
    signature: "48 89 5C 24 ?? 57 48 81 EC ?? ?? ?? ?? 48 8B 05 ?? ?? ?? ?? 48 33 C4 \
                48 89 84 24 ?? ?? ?? ?? 48 8B FA 4C 8B C2 48 8D 94 24 ?? ?? ?? ?? 48 8B D9 \
                E8 ?? ?? ?? ?? 80 BC 24 ?? ?? ?? ?? 00 74 ?? 48 8B CF E8 ?? ?? ?? ?? \
                8B 84 24 ?? ?? ?? ?? EB ?? 8B 43 ?? 48 8B CB 89 44 24 ?? FF C0 89 43",
    rva_hint: 0xD2_DF20,
};

/// `void UpdateOnWidget(UUserWidget*, int32 Id, float Elapsed, float Duration)`: the
/// progress event of the subtitle that a Sequencer section currently holds. The section's
/// `Evaluate` queues it after its show tokens, and only while the playback time is still
/// inside the section, so it is never sent for a line that was swept past.
///
/// Every RIP displacement, call target, stack size and the widget vtable slot is
/// wildcarded; the two float spills keep the skeleton unique in the analysed image.
pub(super) const SUBTITLE_PROGRESS: SignatureSite = SignatureSite {
    label: "Dispatch subtitle progress",
    signature: "40 53 57 48 83 EC ?? 48 8B 05 ?? ?? ?? ?? 48 33 C4 48 89 44 24 ?? \
                48 8B 19 48 8B F9 89 54 24 ?? 48 8B 15 ?? ?? ?? ?? \
                F3 0F 11 54 24 ?? F3 0F 11 5C 24 ?? E8 ?? ?? ?? ?? 48 8B D0 \
                4C 8D 44 24 ?? 48 8B CF FF 93 ?? ?? ?? ??",
    rva_hint: 0xD3_1EE0,
};

/// Native helper class of the dispatcher portrait card's voice meter. Its constructor and
/// exec thunks have shapes shared by dozens of other functions, so they are found through
/// reflection, not by signature.
pub(super) const CARD_CLASS: &str = "DispatchFMODMeteringDSP";

/// UFUNCTION the card's Blueprint calls every ~70 ms while the card is visible.
pub(super) const CARD_TEXT_FUNCTION: &str = "CheckInitialized";

/// The card line is a local `FString` of the calling Blueprint function, at this offset in
/// its `FFrame::Locals` block. Text keeps the game's `^word^` highlight markup.
pub(super) const CARD_TEXT_LOCAL: usize = 0x28;

/// `DispatchFMODMeteringDSP::DispatchFMODMeteringDSP` for this build, when reflection
/// is unavailable.
pub(super) const PINNED_CARD_START: PinnedSite = PinnedSite {
    label: "Dispatch card start",
    rva: 0xDC_42A0,
    prologue: &[0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xD9, 0xE8],
};

/// `DispatchFMODMeteringDSP::execCheckInitialized` for this build, when reflection is
/// unavailable.
pub(super) const PINNED_CARD_TEXT: PinnedSite = PinnedSite {
    label: "Dispatch card text",
    rva: 0xDE_EE20,
    prologue: &[
        0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x18, 0x57, 0x48, 0x83, 0xEC, 0x20,
        0x33, 0xFF, 0x48, 0x8B, 0xDA,
    ],
};

#[cfg(test)]
mod tests {
    use gr_hook_plugins_core::game_engines::ue4::SignatureSite;

    use super::{
        ADD_SUBTITLE, PINNED_CARD_START, PINNED_CARD_TEXT, SUBTITLE_FUNNEL, SUBTITLE_PROGRESS,
    };

    /// Line continuations must not glue two bytes together; each skeleton keeps the
    /// length that was unique in the analysed image and begins with the prologue.
    fn tokens(site: &SignatureSite) -> Vec<&'static str> {
        let tokens: Vec<&str> = site.signature.split_whitespace().collect();
        assert!(tokens
            .iter()
            .all(|t| *t == "??" || (t.len() == 2 && u8::from_str_radix(t, 16).is_ok())));
        tokens
    }

    #[test]
    fn funnel_signature_is_well_formed() {
        let tokens = tokens(&SUBTITLE_FUNNEL);
        assert_eq!(tokens.len(), 103);
        assert_eq!(tokens[..4], ["40", "53", "56", "57"]);
    }

    #[test]
    fn confirmation_signatures_are_well_formed() {
        let add = tokens(&ADD_SUBTITLE);
        assert_eq!(add.len(), 94);
        assert_eq!(add[..2], ["48", "89"]);

        let progress = tokens(&SUBTITLE_PROGRESS);
        assert_eq!(progress.len(), 73);
        assert_eq!(progress[..3], ["40", "53", "57"]);
    }

    #[test]
    fn pinned_prologues_cover_the_detour_patch() {
        assert!(PINNED_CARD_START.prologue.len() >= 5);
        assert!(PINNED_CARD_TEXT.prologue.len() >= 5);
    }
}
