//! Cutscene subtitles are spoken when the game confirms them, not when they are shown.
//!
//! The Sequencer subtitle section (`AdHocSubtitlesSectionTemplate::Evaluate`) queues, for
//! one playback update, a show token for every slice whose start lies in the played range,
//! then one progress token, and only while the playback time is still inside the section.
//! When an update covers several slices (the game plays a stretch of a sequence at
//! once), every crossed slice is shown and replaced by the next one before anything is
//! drawn. Speaking every show replayed the conversation so far as a burst.
//!
//! The progress token carries the id the section holds *after* its shows ran, which is
//! the line that stays on screen. So a cutscene line is held by id until its first progress
//! update and spoken then. Lines that were replaced or whose section already ended never
//! get one. This is ordering between the game's own events: no timer, no frame counting.

#![cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Unconfirmed lines kept at most. A swept line is never confirmed and stays until it is
/// pushed out; a sweep crosses a handful of lines, so this bounds memory, not behaviour.
const HELD: usize = 32;

/// Cutscene lines shown but not yet confirmed by a progress update, oldest first.
#[derive(Debug)]
pub(super) struct CutsceneLines {
    held: Mutex<Vec<(i32, String)>>,
}

impl CutsceneLines {
    pub(super) const fn new() -> Self {
        Self {
            held: Mutex::new(Vec::new()),
        }
    }

    /// The section showed `text` under `id`. Returns the oldest held line if it had to
    /// be pushed out (it was swept past and never confirmed).
    pub(super) fn shown(&self, id: i32, text: String) -> Option<(i32, String)> {
        let mut held = self.lock();
        let evicted = (held.len() >= HELD).then(|| held.remove(0));
        held.push((id, text));
        evicted
    }

    /// A progress update for `id`: the first one releases the line to be spoken; later
    /// ones (every update while it stays on screen) find nothing.
    pub(super) fn progressed(&self, id: i32) -> Option<String> {
        let mut held = self.lock();
        let index = held.iter().position(|(held_id, _)| *held_id == id)?;
        Some(held.remove(index).1)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(i32, String)>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::{CutsceneLines, HELD};

    /// The captured burst: the section replays two earlier slices and the current one in
    /// one update; its progress token names only the current one.
    #[test]
    fn sweep_speaks_only_the_line_the_section_holds() {
        let lines = CutsceneLines::new();
        lines.shown(7, "Nie. Nie! To nie ja.".into());
        lines.shown(8, "Dziwna sprawa, była taka pani,".into());
        lines.shown(9, "uśmiechnięta pani...".into());

        assert_eq!(lines.progressed(9).as_deref(), Some("uśmiechnięta pani..."));
        assert_eq!(lines.progressed(9), None);
    }

    #[test]
    fn normal_playback_speaks_each_line_once() {
        let lines = CutsceneLines::new();
        lines.shown(1, "Tak jest.".into());
        assert_eq!(lines.progressed(1).as_deref(), Some("Tak jest."));
        lines.shown(2, "Pewnie.".into());
        assert_eq!(lines.progressed(1), None);
        assert_eq!(lines.progressed(2).as_deref(), Some("Pewnie."));
    }

    /// The same text shown again under a new id is a real repeat and is spoken again.
    #[test]
    fn identical_text_with_new_id_is_spoken_again() {
        let lines = CutsceneLines::new();
        lines.shown(1, "Widziałam go w bieliźnie.".into());
        assert!(lines.progressed(1).is_some());
        lines.shown(2, "Widziałam go w bieliźnie.".into());
        assert!(lines.progressed(2).is_some());
    }

    /// Progress for an id that was never held (a direct-path line, or nothing shown yet)
    /// changes nothing.
    #[test]
    fn unknown_progress_is_ignored() {
        let lines = CutsceneLines::new();
        lines.shown(3, "Co?".into());
        assert_eq!(lines.progressed(0), None);
        assert_eq!(lines.progressed(4), None);
        assert_eq!(lines.progressed(3).as_deref(), Some("Co?"));
    }

    #[test]
    fn unconfirmed_lines_are_pushed_out_oldest_first() {
        let lines = CutsceneLines::new();
        for id in 0..HELD as i32 {
            assert_eq!(lines.shown(id, format!("line {id}")), None);
        }
        assert_eq!(lines.shown(100, "new".into()), Some((0, "line 0".into())));
        assert_eq!(lines.progressed(0), None);
        assert_eq!(lines.progressed(100).as_deref(), Some("new"));
    }
}
