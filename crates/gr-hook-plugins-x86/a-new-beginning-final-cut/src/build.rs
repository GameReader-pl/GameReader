use gr_hook_plugins_core::game_engines::vis3::{SiteRvas, Vis3Build};

/// GOG `anb.exe`, Visionaire Studio 3.7.1, SHA-256
/// `f98defb5dcb0ee677d41253c70dc832660e0a51e0f251230ce1e71487dc62efa`.
///
/// The image has no `.reloc` section and no DYNAMICBASE, so it always loads at
/// `0x400000` and these RVAs are exact for this build. The two globals have no
/// signature fallback: re-verify them after a game update.
#[cfg_attr(not(all(windows, target_arch = "x86")), allow(dead_code))]
pub(super) const ANB: Vis3Build = Vis3Build {
    module: "anb.exe",
    sites: SiteRvas {
        foreground_slot_context: 0x4E9E0,
        show_text: 0x4E800,
        update_text: 0x3CA10,
        construct_text: 0x3B9A0,
        background_construct_call: 0x51CA0,
        movie_selector: 0x1AE530,
        movie_publish: 0x1AC091,
    },
    game_singleton_rva: 0x5F36A0,
    subtitle_handler_rva: 0x61D624,
};
