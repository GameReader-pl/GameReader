//! 5-state subtitle FSM. The same shape vuxify uses — Idle → Candidate →
//! Stable → Active → Cooling → back to Idle — drives debouncing of the OCR
//! stream so we don't emit the same line three times in a row.

/// Result of a per-frame FSM update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmTransition {
    /// No-op — same line as the previous frame.
    None,
    /// Emit the current text.
    Emit,
    /// Clear the active text (window closed).
    Clear,
    /// A different line replaced the active one and is emitted on this same
    /// frame: the previous candidate is retired (as with [`Self::Clear`]) and
    /// the new text is published (as with [`Self::Emit`]). Only returned when
    /// `stable_frames == 0`; with a confirmation window the replacement
    /// returns `Clear` and emits once the new candidate settles.
    Replace,
}

impl FsmTransition {
    /// Whether the caller should publish the current text on this frame.
    #[must_use]
    pub fn emits(self) -> bool {
        matches!(self, Self::Emit | Self::Replace)
    }

    /// Whether this frame retired the previous candidate, so the text read on
    /// this frame starts a new occurrence.
    #[must_use]
    pub fn retires_previous(self) -> bool {
        matches!(self, Self::Clear | Self::Replace)
    }
}

/// FSM configuration. Defaults mirror vuxify: similarity 0.85, stable 1
/// frame, disappear 5 frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FsmConfig {
    pub similarity_threshold: f64,
    pub stable_frames: u32,
    pub disappear_frames: u32,
    pub typewriter: bool,
}

impl Default for FsmConfig {
    fn default() -> Self {
        Self {
            similarity_threshold: 0.85,
            stable_frames: 1,
            disappear_frames: 5,
            typewriter: false,
        }
    }
}

/// Where a per-ROI FSM stands after its latest update, so the dev preview can
/// say why a recognised line was not emitted on this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmStatus {
    /// Nothing on screen.
    Idle,
    /// A new line is being confirmed: `seen` of the `needed` consecutive
    /// frames have read it (`stable_frames + 1` in total).
    Confirming { seen: u32, needed: u32 },
    /// The line on screen was already emitted and is still the same line.
    Showing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FsmState {
    Idle,
    Candidate,
    Stable,
    Active,
    Cooling,
}

/// Per-ROI FSM. Input is the joined recognized text + the average confidence.
/// Output is the transition the caller should publish.
#[derive(Debug, Clone)]
pub struct SubtitleFsm {
    state: FsmState,
    config: FsmConfig,
    current: String,
    confidence: f32,
    stable_counter: u32,
    disappear_counter: u32,
    active_counter: u32,
    /// Whether anything has been published since the region last went quiet.
    /// Deliberately *not* cleared when the text changes: the FSM cannot tell a
    /// re-reading of the line on screen from the next subtitle replacing it, so
    /// it reports "not a first reading" for both and lets the session settle it
    /// on the resolved pack entry. Only a genuine disappearance clears it.
    published: bool,
    /// Whether the most recent `Emit` was the first reading of a newly-appeared
    /// subtitle. Read via [`SubtitleFsm::last_emit_was_first_reading`].
    last_emit_first_reading: bool,
}

impl SubtitleFsm {
    #[must_use]
    pub fn new(config: FsmConfig) -> Self {
        Self {
            state: FsmState::Idle,
            config,
            current: String::new(),
            confidence: 0.0,
            stable_counter: 0,
            disappear_counter: 0,
            active_counter: 0,
            published: false,
            last_emit_first_reading: true,
        }
    }

    /// Whether the `Emit` this FSM just returned was the first reading of a
    /// newly-appeared subtitle, as opposed to a changed reading of one the
    /// region is already showing. Only meaningful immediately after an `Emit`.
    #[must_use]
    pub fn last_emit_was_first_reading(&self) -> bool {
        self.last_emit_first_reading
    }

    /// Where this FSM stands after its latest update.
    #[must_use]
    pub fn status(&self) -> FsmStatus {
        match self.state {
            FsmState::Idle => FsmStatus::Idle,
            FsmState::Candidate => FsmStatus::Confirming {
                seen: self.stable_counter + 1,
                needed: self.config.stable_frames + 1,
            },
            FsmState::Stable | FsmState::Active | FsmState::Cooling => FsmStatus::Showing,
        }
    }

    /// Feed one frame of recognized text + confidence into the FSM. Returns
    /// the transition the caller should publish (`Emit`, `Clear`, or `None`).
    pub fn update(&mut self, text: &str, confidence: f32) -> FsmTransition {
        let confidence = confidence as f64;

        if text.is_empty() {
            return self.tick_clear();
        }

        if self.config.typewriter
            && !self.current.is_empty()
            && crate::text_similarity::is_prefix_extension(
                &self.current,
                text,
                self.config.similarity_threshold,
            )
        {
            self.current = text.to_owned();
            return self.tick_growth(confidence);
        }

        if !self.current.is_empty() && self.is_same_line(text) {
            // Same line continuing — stays put.
            return self.tick_same_line(confidence);
        }

        // Different line.
        match self.state {
            FsmState::Idle | FsmState::Cooling => {
                self.current = text.to_owned();
                self.confidence = confidence as f32;
                self.stable_counter = 0;
                self.disappear_counter = 0;
                if self.config.stable_frames == 0 {
                    self.transition_to_active()
                } else {
                    self.state = FsmState::Candidate;
                    FsmTransition::None
                }
            }
            FsmState::Candidate | FsmState::Stable | FsmState::Active => {
                let prev = std::mem::replace(&mut self.current, text.to_owned());
                self.confidence = confidence as f32;
                self.state = FsmState::Candidate;
                self.stable_counter = 0;
                self.disappear_counter = 0;
                self.active_counter = 0;
                if self.config.stable_frames == 0 {
                    // No confirmation window: publish the replacement on the
                    // frame it appears, exactly as `Idle` does for a first
                    // reading. Waiting for a second frame here cost one full
                    // capture interval on every back-to-back subtitle.
                    let emitted = self.transition_to_active();
                    return if prev.is_empty() {
                        emitted
                    } else {
                        FsmTransition::Replace
                    };
                }
                if !prev.is_empty() {
                    FsmTransition::Clear
                } else {
                    FsmTransition::None
                }
            }
        }
    }

    /// Whether `text` is the line this FSM is already holding.
    ///
    /// Before the line has been emitted (`Idle`/`Candidate`) this is the fuzzy
    /// test: the candidate is still settling, consecutive reads of the same
    /// pixels differ by a dropped diacritic or a misread glyph, and folding
    /// those together is exactly what the debounce is for.
    ///
    /// Once the line has gone out (`Stable`/`Active`/`Cooling`) the test is
    /// exact. A changed reading of an already-emitted line has to be published
    /// again, because nothing here can tell recognition noise from the next
    /// subtitle: a line and the next one quoting it back score 0.92, well above
    /// the 0.85 floor, and in the logged RDR2 case the second reads as a
    /// two-character growth of the first. Only the pack knows which lines
    /// exist, so the reading goes to the session and is suppressed there if it
    /// resolves to the clip already playing.
    fn is_same_line(&self, text: &str) -> bool {
        match self.state {
            FsmState::Idle | FsmState::Candidate => crate::text_similarity::similarity_gte(
                &self.current,
                text,
                self.config.similarity_threshold,
            ),
            FsmState::Stable | FsmState::Active | FsmState::Cooling => {
                crate::text_similarity::same_line(&self.current, text)
            }
        }
    }

    fn tick_growth(&mut self, confidence: f64) -> FsmTransition {
        match self.state {
            FsmState::Idle => self.tick_same_line(confidence),
            FsmState::Candidate => self.tick_same_line(confidence),
            FsmState::Stable | FsmState::Active | FsmState::Cooling => {
                self.confidence = (confidence as f32).max(self.confidence);
                self.disappear_counter = 0;
                self.state = FsmState::Active;
                self.active_counter += 1;
                self.mark_published();
                FsmTransition::Emit
            }
        }
    }

    fn tick_same_line(&mut self, confidence: f64) -> FsmTransition {
        match self.state {
            FsmState::Idle => {
                self.confidence = confidence as f32;
                self.stable_counter = 0;
                if self.config.stable_frames == 0 {
                    self.transition_to_active()
                } else {
                    self.state = FsmState::Candidate;
                    FsmTransition::None
                }
            }
            FsmState::Candidate => {
                self.stable_counter += 1;
                self.disappear_counter = 0;
                self.confidence = (confidence as f32).max(self.confidence);
                if self.stable_counter >= self.config.stable_frames {
                    self.state = FsmState::Stable;
                    self.transition_to_active()
                } else {
                    FsmTransition::None
                }
            }
            FsmState::Stable | FsmState::Active => {
                self.confidence = (confidence as f32).max(self.confidence);
                self.disappear_counter = 0;
                if self.state == FsmState::Stable {
                    self.state = FsmState::Active;
                }
                self.active_counter += 1;
                FsmTransition::None
            }
            FsmState::Cooling => {
                self.confidence = (confidence as f32).max(self.confidence);
                self.disappear_counter = 0;
                self.state = FsmState::Active;
                self.active_counter += 1;
                FsmTransition::None
            }
        }
    }

    fn transition_to_active(&mut self) -> FsmTransition {
        self.state = FsmState::Active;
        self.active_counter = 1;
        self.mark_published();
        FsmTransition::Emit
    }

    fn mark_published(&mut self) {
        self.last_emit_first_reading = !self.published;
        self.published = true;
    }

    fn tick_clear(&mut self) -> FsmTransition {
        match self.state {
            FsmState::Idle => FsmTransition::None,
            FsmState::Candidate => {
                if self.published {
                    // A changed reading can be interrupted by one missed OCR
                    // frame. It must get the same disappearance grace as Active.
                    self.disappear_counter += 1;
                    self.stable_counter = 0;
                    if self.disappear_counter < self.config.disappear_frames {
                        return FsmTransition::None;
                    }
                }
                self.state = FsmState::Idle;
                self.current.clear();
                self.confidence = 0.0;
                self.stable_counter = 0;
                self.disappear_counter = 0;
                self.published = false;
                FsmTransition::None
            }
            FsmState::Stable | FsmState::Active => {
                self.state = FsmState::Cooling;
                self.disappear_counter = 1;
                FsmTransition::None
            }
            FsmState::Cooling => {
                self.disappear_counter += 1;
                if self.disappear_counter >= self.config.disappear_frames {
                    self.state = FsmState::Idle;
                    self.current.clear();
                    self.confidence = 0.0;
                    self.stable_counter = 0;
                    self.disappear_counter = 0;
                    self.active_counter = 0;
                    self.published = false;
                    FsmTransition::Clear
                } else {
                    FsmTransition::None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noisy_candidate_then_one_missed_frame_keeps_published_history() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("Wszystko w porządku?", 0.9), FsmTransition::Emit);
        fsm.update("Wszystko w porzadku?", 0.9);
        fsm.update("", 0.0);
        fsm.update("Wszystko w porządku?", 0.9);
        fsm.update("Wszystko w porządku?", 0.9);
        assert!(!fsm.last_emit_was_first_reading());
    }

    fn config_stable_frames(n: u32) -> FsmConfig {
        FsmConfig {
            stable_frames: n,
            ..FsmConfig::default()
        }
    }

    #[test]
    fn stable_frames_zero_emits_on_first_update() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::Emit);
        // Same line again — already active, no re-emit.
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::None);
    }

    #[test]
    fn stable_frames_zero_line_replacement_emits_on_the_same_frame() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("A", 0.9), FsmTransition::Emit);
        // A different line replaces A and is published on the frame it
        // appears, not one capture interval later.
        assert_eq!(fsm.update("B", 0.9), FsmTransition::Replace);
        assert!(!fsm.last_emit_was_first_reading());
        assert_eq!(fsm.update("B", 0.9), FsmTransition::None);
    }

    #[test]
    fn stable_frames_one_line_replacement_still_waits_for_confirmation() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(1));
        fsm.update("A", 0.9);
        assert_eq!(fsm.update("A", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("B", 0.9), FsmTransition::Clear);
        assert_eq!(fsm.update("B", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn stable_frames_zero_disappear_still_clears() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("hello", 0.9), FsmTransition::Emit);
        // 4 empty frames → no Clear yet, then the 5th disappear frame clears.
        for _ in 0..4 {
            assert_eq!(fsm.update("", 0.0), FsmTransition::None);
        }
        assert_eq!(fsm.update("", 0.0), FsmTransition::Clear);
    }

    #[test]
    fn identical_text_emits_after_one_stable_frame() {
        let mut fsm = SubtitleFsm::new(FsmConfig::default());
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::None);
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::None);
    }

    #[test]
    fn different_text_clears_then_resets() {
        let mut fsm = SubtitleFsm::new(FsmConfig::default());
        fsm.update("A", 0.9);
        assert_eq!(fsm.update("A", 0.9), FsmTransition::Emit);
        // Now switch to B — emit Clear on the transition, then Candidate.
        assert_eq!(fsm.update("B", 0.9), FsmTransition::Clear);
        assert_eq!(fsm.update("B", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn disappear_after_five_empty_frames() {
        let mut fsm = SubtitleFsm::new(FsmConfig::default());
        fsm.update("hello", 0.9);
        fsm.update("hello", 0.9);
        // 4 empty frames → no Clear yet
        for _ in 0..4 {
            assert_eq!(fsm.update("", 0.0), FsmTransition::None);
        }
        assert_eq!(fsm.update("", 0.0), FsmTransition::Clear);
    }

    /// The two RDR2 lines that exposed this: a plain line and the *next*
    /// subtitle quoting it back. They differ only in punctuation, so their
    /// Indel similarity is 0.92 — above the 0.85 floor.
    const PLAIN: &str = "Przymknij się, co?";
    const QUOTED: &str = "„Przymknij się, co?”.";

    #[test]
    fn cooling_line_does_not_absorb_a_similar_but_different_line() {
        // Once a line has left the screen the next text is a *fresh render*,
        // so the fuzzy tolerance — which exists for re-reads of the same
        // pixels — must not apply. Otherwise the second subtitle is swallowed
        // and never plays.
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update(PLAIN, 0.9), FsmTransition::Emit);
        // One empty frame: Active → Cooling, still inside the disappear grace.
        assert_eq!(fsm.update("", 0.0), FsmTransition::None);
        assert_eq!(fsm.update(QUOTED, 0.9), FsmTransition::Emit);
    }

    #[test]
    fn a_settling_candidate_absorbs_recognition_noise() {
        // Before the line goes out the fuzzy test still applies: that is what
        // the debounce window is for, and nothing has been published yet that a
        // later reading could contradict.
        let mut fsm = SubtitleFsm::new(config_stable_frames(2));
        assert_eq!(fsm.update("Wszystko w porządku?", 0.9), FsmTransition::None);
        assert_eq!(fsm.update("Wszystko w porzadku?", 0.9), FsmTransition::None);
        assert_eq!(fsm.update("Wszystko w porządku?", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn an_emitted_line_republishes_a_changed_reading() {
        // After the line has gone out, a changed reading is republished so the
        // pack can rule on it — the FSM cannot tell noise from the next
        // subtitle, and guessing wrong loses a line entirely.
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("Przymknij się, co?", 0.9), FsmTransition::Emit);
        assert_eq!(
            fsm.update("Przymknij się, co?\".", 0.9),
            FsmTransition::Replace
        );
        assert_eq!(
            fsm.update("Przymknij się, co?\".", 0.9),
            FsmTransition::None
        );
    }

    #[test]
    fn an_emitted_line_stays_quiet_while_its_reading_is_unchanged() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("Przymknij się, co?", 0.9), FsmTransition::Emit);
        for _ in 0..4 {
            assert_eq!(fsm.update("Przymknij się, co?", 0.9), FsmTransition::None);
        }
    }

    #[test]
    fn cooling_line_still_suppresses_an_identical_reappearance() {
        // The other half of the rule: identical text returning is the same
        // line flickering, not a new utterance. Must stay suppressed.
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update(PLAIN, 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("", 0.0), FsmTransition::None);
        assert_eq!(fsm.update(PLAIN, 0.9), FsmTransition::None);
    }

    #[test]
    fn empty_text_in_idle_is_noop() {
        let mut fsm = SubtitleFsm::new(FsmConfig::default());
        assert_eq!(fsm.update("", 0.0), FsmTransition::None);
        assert_eq!(fsm.update("", 0.0), FsmTransition::None);
    }

    #[test]
    fn similarity_full_match() {
        assert!((crate::text_similarity::similarity("abc", "abc") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn similarity_zero_for_disjoint() {
        let s = crate::text_similarity::similarity("ab", "cd");
        assert!(s.abs() < 1e-9);
    }

    fn typewriter_config(stable_frames: u32) -> FsmConfig {
        FsmConfig {
            stable_frames,
            typewriter: true,
            ..FsmConfig::default()
        }
    }

    #[test]
    fn typewriter_growth_emits_on_first_frame_with_stable_zero() {
        let mut fsm = SubtitleFsm::new(typewriter_config(0));
        assert_eq!(fsm.update("Witaj świ", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("Witaj świecie", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn typewriter_growth_emits_with_stable_one_after_confirm() {
        let mut fsm = SubtitleFsm::new(typewriter_config(1));
        assert_eq!(fsm.update("Witaj", 0.9), FsmTransition::None);
        assert_eq!(fsm.update("Witaj świecie", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn typewriter_growth_updates_current_between_frames() {
        let mut fsm = SubtitleFsm::new(typewriter_config(1));
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::None);
        assert_eq!(fsm.update("Hello world, friend", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("Hello world, friend!", 0.9), FsmTransition::Emit);
    }

    #[test]
    fn typewriter_replacement_still_clears() {
        let mut fsm = SubtitleFsm::new(FsmConfig {
            stable_frames: 0,
            typewriter: true,
            ..FsmConfig::default()
        });
        assert_eq!(fsm.update("Hello", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("Goodbye", 0.9), FsmTransition::Replace);
        assert_eq!(fsm.update("Goodbye", 0.9), FsmTransition::None);
    }

    #[test]
    fn typewriter_off_growth_treated_as_replacement() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(0));
        assert_eq!(fsm.update("Witaj", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.update("Witaj świecie", 0.9), FsmTransition::Replace);
    }

    #[test]
    fn status_reports_confirmation_progress_then_showing() {
        let mut fsm = SubtitleFsm::new(config_stable_frames(2));
        assert_eq!(fsm.status(), FsmStatus::Idle);
        assert_eq!(fsm.update("Kto tam?", 0.9), FsmTransition::None);
        assert_eq!(fsm.status(), FsmStatus::Confirming { seen: 1, needed: 3 });
        assert_eq!(fsm.update("Kto tam?", 0.9), FsmTransition::None);
        assert_eq!(fsm.status(), FsmStatus::Confirming { seen: 2, needed: 3 });
        assert_eq!(fsm.update("Kto tam?", 0.9), FsmTransition::Emit);
        assert_eq!(fsm.status(), FsmStatus::Showing);
        assert_eq!(fsm.update("Kto tam?", 0.9), FsmTransition::None);
        assert_eq!(fsm.status(), FsmStatus::Showing);
    }
}
