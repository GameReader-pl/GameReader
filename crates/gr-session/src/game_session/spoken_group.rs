//! The most recent group of pack entries whose audio the session accepted.
//!
//! OCR reports a line again whenever it disappears and reappears (a menu, a
//! pause, a scene cut). The existing line-lifetime history suppresses a
//! re-reading while the tracked visual line is still alive, but a genuine new
//! occurrence starts a fresh lifetime, so the pack resolution alone cannot
//! tell it apart from the next line. This state adds the missing memory: the
//! resolved pack entries of the most recently *spoken* group.
//!
//! A group is built from one detection at a time, so the semantics stay small:
//!
//! - ordinary (single-utterance) detections contribute at most one entry;
//! - a segmented detection contributes every entry that resolved from its
//!   per-line breakdown, which is the separate-speakers set;
//! - each resolved segment is compared against a snapshot taken **before** the
//!   group is processed, so two segments from one detection cannot influence
//!   each other's suppression decision;
//! - a matching companion that is still part of the new group is retained when
//!   a different entry is accepted, so a returning mixed group stays quiet as a
//!   whole;
//! - the group is replaced only when audio accepted at least one entry, and
//!   never cleared by absence, an unmatched detection or a failed playback.
//!
//! The state lives in the pump task and is therefore session-scoped: a new
//! session starts with an empty group.

use gr_core::SubtitleId;

/// Session-local memory of the most recent spoken group.
#[derive(Debug, Default)]
pub(super) struct SpokenGroup {
    enabled: bool,
    recent: Vec<SubtitleId>,
}

/// One detection's view of the group.
///
/// `prior` is the snapshot every segment is compared against. `kept` collects
/// prior entries that are still present in this detection, and `accepted`
/// collects entries whose audio the engine actually accepted. Both are folded
/// into the next group only when at least one entry was accepted.
#[derive(Debug, Default)]
pub(super) struct SpokenGroupTxn {
    enabled: bool,
    prior: Vec<SubtitleId>,
    kept: Vec<SubtitleId>,
    accepted: Vec<SubtitleId>,
}

impl SpokenGroup {
    /// `enabled` is the persisted setting combined with the session source:
    /// the feature only applies to OCR, because HOOK's event stream does not
    /// report disappearance.
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            recent: Vec::new(),
        }
    }

    /// Starts one detection's group transaction against the current snapshot.
    pub(super) fn begin(&self) -> SpokenGroupTxn {
        SpokenGroupTxn {
            enabled: self.enabled,
            prior: if self.enabled {
                self.recent.clone()
            } else {
                Vec::new()
            },
            kept: Vec::new(),
            accepted: Vec::new(),
        }
    }

    /// Folds a finished detection into the most recent group.
    ///
    /// With no accepted audio there is nothing to advance, so absence,
    /// unmatched text and a failed read/playback leave the previous group
    /// untouched. Otherwise the new group is exactly the prior entries that
    /// were still present plus the entries this detection got onto the audio
    /// queue, in processing order.
    pub(super) fn commit(&mut self, txn: SpokenGroupTxn) {
        if !self.enabled || txn.accepted.is_empty() {
            return;
        }
        let mut next = txn.kept;
        for id in txn.accepted {
            if !next.contains(&id) {
                next.push(id);
            }
        }
        if next != self.recent {
            // Once per spoken group, not per frame: TRACE keeps it out of
            // shipped logs but makes the replay decision inspectable.
            tracing::trace!(
                entries = next.len(),
                ids = ?next,
                "most recent spoken group updated"
            );
            self.recent = next;
        }
    }
}

impl SpokenGroupTxn {
    /// Whether `id` was part of the most recent spoken group before this
    /// detection started. This is only consulted after the existing
    /// lifetime/last-clip replay check misses, which is what limits it to a
    /// new occurrence of an entry that was already spoken.
    pub(super) fn suppresses(&self, id: &SubtitleId) -> bool {
        self.enabled && self.prior.contains(id)
    }

    /// Remembers that a prior entry was present in this detection even though
    /// its audio did not start now (existing replay suppression, or the new
    /// group suppression). It is retained in the next group only if this
    /// detection also gets a different entry accepted by audio.
    pub(super) fn keep_companion(&mut self, id: &SubtitleId) {
        if self.enabled && self.prior.contains(id) && !self.kept.contains(id) {
            self.kept.push(id.clone());
        }
    }

    /// Records an entry whose clip the audio engine accepted. Read failures and
    /// rejected playback do not call this, so they cannot advance the group.
    pub(super) fn accept(&mut self, id: &SubtitleId) {
        if self.enabled && !self.accepted.contains(id) {
            self.accepted.push(id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> SubtitleId {
        SubtitleId::new(value)
    }

    fn ids(group: &SpokenGroup) -> Vec<String> {
        group
            .recent
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect()
    }

    #[test]
    fn a_new_entry_replaces_a_singleton_group() {
        let mut group = SpokenGroup::new(true);
        let mut txn = group.begin();
        txn.accept(&id("a"));
        group.commit(txn);
        assert_eq!(ids(&group), ["a"]);

        let mut txn = group.begin();
        assert!(txn.suppresses(&id("a")));
        assert!(!txn.suppresses(&id("b")));
        txn.accept(&id("b"));
        group.commit(txn);
        assert_eq!(ids(&group), ["b"]);
    }

    #[test]
    fn a_reappearing_entry_without_any_audio_keeps_the_group() {
        let mut group = SpokenGroup::new(true);
        let mut txn = group.begin();
        txn.accept(&id("a"));
        group.commit(txn);

        // A pure return: the entry is suppressed and no different entry plays.
        let mut txn = group.begin();
        assert!(txn.suppresses(&id("a")));
        txn.keep_companion(&id("a"));
        group.commit(txn);
        assert_eq!(ids(&group), ["a"]);

        // An unmatched detection and a failed playback pass no accepted ids.
        group.commit(group.begin());
        assert_eq!(ids(&group), ["a"]);
    }

    #[test]
    fn a_mixed_group_retains_its_returning_companion() {
        let mut group = SpokenGroup::new(true);
        let mut txn = group.begin();
        txn.accept(&id("a"));
        group.commit(txn);

        // `a` is the returning companion; `b` is the new line that actually
        // plays. The next group must contain both, otherwise `a` would become
        // playable again as soon as the group advances past it.
        let mut txn = group.begin();
        assert!(txn.suppresses(&id("a")));
        txn.keep_companion(&id("a"));
        assert!(!txn.suppresses(&id("b")));
        txn.accept(&id("b"));
        group.commit(txn);
        assert_eq!(ids(&group), ["a", "b"]);

        let mut txn = group.begin();
        assert!(txn.suppresses(&id("a")));
        assert!(txn.suppresses(&id("b")));
        assert!(!txn.suppresses(&id("c")));
        txn.keep_companion(&id("a"));
        txn.keep_companion(&id("b"));
        txn.accept(&id("c"));
        group.commit(txn);
        assert_eq!(ids(&group), ["a", "b", "c"]);

        // When the mixed group has moved on and only `c` remains, `a` and `b`
        // leave with it: a later genuine line may speak `a` again.
        let mut txn = group.begin();
        txn.keep_companion(&id("c"));
        txn.accept(&id("d"));
        group.commit(txn);
        assert_eq!(ids(&group), ["c", "d"]);
        let txn = group.begin();
        assert!(!txn.suppresses(&id("a")));
        assert!(txn.suppresses(&id("c")));
    }

    #[test]
    fn a_replaced_group_drops_companions_that_are_no_longer_present() {
        let mut group = SpokenGroup::new(true);
        let mut txn = group.begin();
        txn.accept(&id("a"));
        txn.accept(&id("b"));
        group.commit(txn);
        assert_eq!(ids(&group), ["a", "b"]);

        // Only `b` is still on screen; `c` is the new line that plays.
        let mut txn = group.begin();
        txn.keep_companion(&id("b"));
        txn.accept(&id("c"));
        group.commit(txn);
        assert_eq!(ids(&group), ["b", "c"]);
    }

    #[test]
    fn disabled_state_never_suppresses_or_advances() {
        let mut group = SpokenGroup::new(false);
        let mut txn = group.begin();
        txn.accept(&id("a"));
        group.commit(txn);
        assert!(ids(&group).is_empty());

        let mut txn = group.begin();
        assert!(!txn.suppresses(&id("a")));
        txn.keep_companion(&id("a"));
        txn.accept(&id("b"));
        group.commit(txn);
        assert!(ids(&group).is_empty());
    }
}
