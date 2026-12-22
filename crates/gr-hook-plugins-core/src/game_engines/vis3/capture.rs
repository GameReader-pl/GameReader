//! What each hook does with the engine state it observes. Platform-independent, so the
//! detours stay thin and this logic is testable against a mock host.
//!
//! Nothing is deduplicated: no text, pointer, ID or timing cache. A repeated line on
//! screen is a repeated event; ownership rules alone decide what is speech.

use std::collections::HashSet;
use std::sync::Mutex;

use super::movie::MovieQueue;
use super::owners::{SpeechOwner, SpeechOwners};
use super::text::read_text;
use crate::PluginHost;

/// Resolved engine state shared by every hook.
pub(super) struct Capture {
    pub host: &'static PluginHost,
    pub owners: SpeechOwners,
    /// Absolute address of the movie player's global subtitle handler.
    pub subtitle_handler: usize,
    movie: Mutex<MovieQueue>,
    reported: Mutex<HashSet<&'static str>>,
}

impl Capture {
    pub fn new(host: &'static PluginHost, owners: SpeechOwners, subtitle_handler: usize) -> Self {
        Self {
            host,
            owners,
            subtitle_handler,
            movie: Mutex::new(MovieQueue::new()),
            reported: Mutex::new(HashSet::new()),
        }
    }

    /// After the show function returns: the show gate deletes rejected texts and clears the
    /// slot, so a surviving foreground text is the displayed one.
    pub fn on_show_returned(&self, game: usize) {
        if let Some(text) = self.owners.foreground_text(self.host, game) {
            self.emit_text(text);
        }
    }

    /// The speech owner of a text whose lines are about to be rebuilt.
    pub fn speech_owner(&self, text: usize) -> Option<SpeechOwner> {
        self.owners.owner_of(self.host, text).unwrap_or_else(|_| {
            self.report_once("unreadable background text list");
            None
        })
    }

    pub fn emit_text(&self, text: usize) {
        if let Some(line) = read_text(self.host, text) {
            self.host.emit_subtitle(&line, 1.0);
        }
    }

    pub fn publish_movie(&self, player: usize, record: usize) {
        let result = self.movie_queue().publish(self.host, player, record);
        if let Err(error) = result {
            self.report_once(error);
        }
    }

    pub fn take_movie(&self, player: usize) -> Option<Vec<String>> {
        let result = self
            .movie_queue()
            .take_displayed(self.host, player, self.subtitle_handler);
        result.unwrap_or_else(|error| {
            self.report_once(error);
            None
        })
    }

    pub fn emit_movie(&self, packet: Vec<String>) {
        for cue in packet {
            self.host.emit_subtitle(&cue, 1.0);
        }
    }

    fn movie_queue(&self) -> std::sync::MutexGuard<'_, MovieQueue> {
        self.movie
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Hooks run every frame, so a persistent fault is logged once, not per call.
    fn report_once(&self, error: &'static str) {
        let first = self
            .reported
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(error);
        if first {
            self.host.warn(&format!("Visionaire: {error}"));
        }
    }
}
