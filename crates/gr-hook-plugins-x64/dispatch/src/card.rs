//! The dispatcher portrait card: no native function receives its text, so two sites are
//! combined. The voice-meter helper's constructor runs once per card, 20–60 ms before its
//! first frame, and **arms** the gate. The helper's `CheckInitialized` thunk then runs
//! every ~70 ms while the card is shown; the first call that finds the card line in its
//! caller's frame **takes** the gate and emits once.
//!
//! Nothing is compared or remembered, so this is not deduplication: a constructor call
//! with no card behind it simply leaves the gate armed for the next card, whose own
//! constructor arms it again.

use core::sync::atomic::{AtomicBool, Ordering};

/// One-shot latch between the card's start and its first readable text.
#[derive(Debug, Default)]
pub(super) struct CardGate(AtomicBool);

impl CardGate {
    pub(super) const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    pub(super) fn arm(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Cheap check for the ~70 ms text tick, before any memory is read.
    pub(super) fn is_armed(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Disarm; `true` for exactly one caller per [`CardGate::arm`].
    pub(super) fn take(&self) -> bool {
        self.0
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// The on-screen card line, or `None` when the frame slot holds something else (an
/// identifier, an empty buffer). Real lines are sentences, so they contain a space.
pub(super) fn card_line(raw: &str) -> Option<String> {
    if raw.chars().count() < 3 || !raw.contains(' ') {
        return None;
    }
    let plain = raw.replace('^', "");
    let plain = plain.trim();
    (!plain.is_empty()).then(|| plain.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{card_line, CardGate};

    #[test]
    fn gate_emits_once_per_arm() {
        let gate = CardGate::new();
        assert!(!gate.is_armed());
        assert!(!gate.take());

        gate.arm();
        gate.arm();
        assert!(gate.is_armed());
        assert!(gate.take());
        assert!(!gate.take());
        assert!(!gate.is_armed());
    }

    #[test]
    fn card_line_strips_highlight_markup() {
        assert_eq!(
            card_line("Get ^Blonde Blazer^ to the bank.").as_deref(),
            Some("Get Blonde Blazer to the bank.")
        );
        assert_eq!(card_line("  ^Copy^ that  ").as_deref(), Some("Copy that"));
    }

    #[test]
    fn card_line_rejects_non_sentences() {
        assert_eq!(card_line("CardId_042"), None);
        assert_eq!(card_line("a "), None);
        assert_eq!(card_line("^ ^"), None);
    }
}
