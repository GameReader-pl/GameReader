//! Which native container owns a `THText` — the only speech-vs-UI evidence used.
//!
//! Speech lives in the game's foreground slot or its background list. The linked-text
//! list owns action labels and startup UI and is never treated as an owner. A null
//! character pointer or positioned-text origin is *not* evidence of UI: filtering on
//! either dropped real subtitles.

use super::layout::{GAME_BACKGROUND_SENTINEL, MAX_BACKGROUND_TEXTS};
use super::memory::read_ptr;
use super::std_list::{self, ListError};
use crate::PluginHost;

/// The speech container a text belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpeechOwner {
    Foreground,
    Background,
}

/// Where the game singleton and its foreground text slot live in this build.
#[derive(Debug, Clone, Copy)]
pub(super) struct SpeechOwners {
    /// Absolute address of the game singleton pointer.
    pub game_singleton: usize,
    /// `[game + foreground_slot]` is the foreground `THText*`.
    pub foreground_slot: usize,
}

impl SpeechOwners {
    /// The foreground `THText*` of `game`, if one survives.
    pub fn foreground_text(&self, host: &PluginHost, game: usize) -> Option<usize> {
        read_ptr(host, game + self.foreground_slot).filter(|&text| text != 0)
    }

    /// The speech owner of `text`, or `None` for UI and unowned texts.
    pub fn owner_of(
        &self,
        host: &PluginHost,
        text: usize,
    ) -> Result<Option<SpeechOwner>, ListError> {
        let Some(game) = read_ptr(host, self.game_singleton).filter(|&game| game != 0) else {
            return Ok(None);
        };
        let foreground =
            read_ptr(host, game + self.foreground_slot).ok_or(ListError::Unreadable)?;
        if foreground == text {
            return Ok(Some(SpeechOwner::Foreground));
        }
        let sentinel =
            read_ptr(host, game + GAME_BACKGROUND_SENTINEL).ok_or(ListError::Unreadable)?;
        if sentinel == 0 {
            return Ok(None);
        }
        let walk = std_list::walk(host, sentinel, MAX_BACKGROUND_TEXTS);
        if walk.values.contains(&text) {
            return Ok(Some(SpeechOwner::Background));
        }
        walk.error.map_or(Ok(None), Err)
    }
}
