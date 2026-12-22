//! Where things are in one game's player executable.
//!
//! Code sites are first checked at these RVAs against the engine's signatures and fall
//! back to a unique signature match elsewhere in the image, so they survive moved code.
//! The two globals have no signature and are trusted as given.

/// RVAs of the engine code sites in one player executable.
#[derive(Debug, Clone, Copy)]
pub struct SiteRvas {
    /// Read-only anchor whose operand holds the game object's foreground-text slot offset.
    pub foreground_slot_context: u32,
    /// Show-text entry.
    pub show_text: u32,
    /// Text-update (line rebuild) entry.
    pub update_text: u32,
    /// `THText` constructor entry.
    pub construct_text: u32,
    /// The background-list creator's `call` to the constructor.
    pub background_construct_call: u32,
    /// Movie subtitle display selector entry.
    pub movie_selector: u32,
    /// Decoder code that publishes a subtitle record through `SDL_LockMutex`.
    pub movie_publish: u32,
}

/// Everything executable-specific the Visionaire Studio 3 adapter needs.
#[derive(Debug, Clone, Copy)]
pub struct Vis3Build {
    /// Player module file name, e.g. `game.exe`.
    pub module: &'static str,
    /// Expected code-site RVAs.
    pub sites: SiteRvas,
    /// RVA of the game singleton pointer.
    pub game_singleton_rva: u32,
    /// RVA of the movie player's global subtitle handler; null means nothing displays.
    pub subtitle_handler_rva: u32,
}
