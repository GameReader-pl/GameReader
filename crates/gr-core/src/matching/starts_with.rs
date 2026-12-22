use std::time::{Duration, Instant};

use super::fragment_range::{ANCHOR_SLACK_CHARS, FREE_ALIGN_MIN_CHARS};
use super::tail_overhang::without_trailing_tokens;
use crate::subtitles_file::{base_letter, normalize};
use crate::{MatchOutcome, MatchResult, SubtitleEntry, SubtitleId, SubtitlesFile};

/// How long after a match the matched entry stays **active** — i.e. treated as
/// "currently being read out" so later pages of it are recognized as
/// continuations instead of new subtitles.
///
/// This is a backstop, not the real expiry: an active entry stops absorbing
/// detections naturally once the reading cursor has walked past its text. The
/// window only exists so a subtitle that was never fully read on screen (the
/// player skipped the dialogue, the session was paused) cannot swallow an
/// unrelated line minutes later. 30 s comfortably outlasts any single TTS clip.
const ACTIVE_WINDOW: Duration = Duration::from_secs(30);

/// The pack entry the session is currently playing, plus how far into it the
/// on-screen text has been read.
///
/// A game that word-wraps one long subtitle renders it as several sequential
/// pages. Each page is a separate OCR detection, but they all belong to the
/// single clip that is already playing. `cursor` is where the last recognized
/// page *started* (in normalized chars), so the search window
/// `normalized[cursor..]` covers both the page currently on screen (a re-read
/// of it still aligns) and everything not yet displayed — while excluding text
/// that has already scrolled by. That keeps a short detection from aligning on
/// a word the player read pages ago.
#[derive(Debug, Clone)]
struct Active {
    /// Id of the entry whose clip is playing — compared against later scan
    /// winners so the same entry is never restarted mid-playback.
    id: SubtitleId,
    /// `normalize(entry.text)` as chars, so alignments can run without
    /// re-normalizing or re-collecting on every detection.
    normalized: Vec<char>,
    /// Start of the most recently recognized page, in chars of `normalized`.
    /// Monotonically non-decreasing, so the search window only ever shrinks.
    cursor: usize,
    /// End of the most recently recognized page — the reading frontier, where
    /// the next page is expected to begin. Also monotonic.
    read_upto: usize,
    /// Last time this entry absorbed a detection. Drives [`ACTIVE_WINDOW`].
    last_seen: Instant,
}

/// "Starts with" subtitle matcher. Fires on the pack line whose beginning
/// agrees with the beginning of the detection (see
/// [`SubtitlesFile::find_starts_with_best`]), so it matches both when the
/// detection carries trailing content after the line (an appended sentence, a
/// speaker suffix, a HOOK buffer that concatenates lines) and when the detection
/// is a capture truncated before a long line finished rendering.
///
/// **Continuations.** The matcher remembers the entry it last fired and, while
/// that entry is `ACTIVE_WINDOW`-fresh, recognizes detections that belong to it
/// as *continuations* ([`MatchOutcome::Continuation`]) rather than as new
/// subtitles — that is what a word-wrapped multi-page subtitle is, and it is
/// checked **before** the pack scan. Alignment is fuzzy, so it survives the OCR
/// glyph noise that broke the previous exact-containment check.
///
/// How much proof a detection needs scales with how much text it carries. From
/// `FREE_ALIGN_MIN_CHARS` up, aligning anywhere in the entry's unread region is
/// enough. Below that — a mid-render capture of a page's first word — content
/// proves nothing (`"Ale"` is a whole pack line of its own, `"Ezio!"` sits
/// inside the word `"znaleziona"`), so the detection must additionally land on
/// the page currently on screen or at the reading frontier. Both halves are
/// load-bearing: without the first, a wrapped tail restarts the clip; without
/// the second, every short line in the pack gets swallowed while a long one
/// plays.
#[derive(Debug)]
pub struct StartsWithMatcher {
    threshold: f64,
    /// Same-text memo. Only ever holds [`MatchOutcome::NoMatch`] — a repeated
    /// identical detection must go back through the active-entry check instead
    /// of replaying a cached `Match` or `Continuation` (the OCR emission gate
    /// only dedups inside a 2 s window, so the same line does re-arrive, and a
    /// cached `Continuation` would skip the `ACTIVE_WINDOW` expiry check that
    /// a fresh evaluation runs).
    last: Option<(String, MatchOutcome)>,
    active: Option<Active>,
}

impl StartsWithMatcher {
    /// Builds a matcher with the given fuzzy similarity floor (0.0–1.0).
    #[must_use]
    pub fn new(threshold: f64) -> Self {
        Self {
            threshold,
            last: None,
            active: None,
        }
    }

    /// Runs a detection through the matcher. Cache hits short-circuit with
    /// `fuzzy_ms = 0.0` and `fuzzy_score = 1.0`. `now` is the session-supplied
    /// clock; it lets tests drive the active window without sleeping.
    pub fn on_text(&mut self, subtitles: &SubtitlesFile, text: &str, now: Instant) -> MatchResult {
        if let Some((_, outcome)) = self.last.as_ref().filter(|(previous, _)| previous == text) {
            return MatchResult {
                outcome: outcome.clone(),
                fuzzy_ms: 0.0,
                fuzzy_score: 1.0,
            };
        }
        let started_at = Instant::now();
        let needle: Vec<char> = normalize(text).chars().collect();
        if needle.is_empty() {
            return self.remember(text, MatchOutcome::NoMatch, started_at, 0.0);
        }

        // 1. Is this a later page of the line already being spoken?
        let absorbed = self
            .absorb_into_active(subtitles, text, &needle, now)
            .or_else(|| self.absorb_without_diacritics(subtitles, text, &needle, now));
        if let Some((id, score)) = absorbed {
            return self.remember(text, MatchOutcome::Continuation { id }, started_at, score);
        }

        // 2. Otherwise ask the pack which line this is.
        let Some((score, entry)) = subtitles.find_starts_with_best_chars(&needle, self.threshold)
        else {
            return self.remember(text, MatchOutcome::NoMatch, started_at, 0.0);
        };

        // 3. The scan can land back on the active entry when the alignment
        //    above missed (a page the cursor already walked past, a detection
        //    that spans the page boundary). Playing it again would restart the
        //    clip from the top, so treat it as a continuation too.
        if let Some(active) = self.active.as_mut() {
            if active.id == entry.id
                && now.saturating_duration_since(active.last_seen) <= ACTIVE_WINDOW
            {
                active.last_seen = now;
                let id = active.id.clone();
                return self.remember(text, MatchOutcome::Continuation { id }, started_at, score);
            }
        }

        let outcome = MatchOutcome::Match {
            id: entry.id.clone(),
            text: entry.text.clone(),
        };
        self.active = Some(Active::opened_by(entry, &needle, self.threshold, now));
        self.remember(text, outcome, started_at, score)
    }

    /// Retries [`Self::absorb_into_active`] with diacritics removed on both
    /// sides, so a short page that lost its ogoneks still belongs to the line
    /// being read. A detection that spells a pack line of its own is left alone.
    fn absorb_without_diacritics(
        &mut self,
        subtitles: &SubtitlesFile,
        text: &str,
        needle: &[char],
        now: Instant,
    ) -> Option<(SubtitleId, f64)> {
        if self.active.is_none() || subtitles.find_by_text(text).is_some() {
            return None;
        }
        // Folding maps one character to one, so the reading position carries over.
        let folded: Vec<char> = needle.iter().copied().map(base_letter).collect();
        let active = self.active.as_mut()?;
        let bare = active.normalized.iter().copied().map(base_letter).collect();
        let original = std::mem::replace(&mut active.normalized, bare);
        let absorbed = self.absorb_into_active(subtitles, text, &folded, now);
        if let Some(active) = self.active.as_mut() {
            active.normalized = original;
        }
        absorbed
    }

    /// Decides whether `needle` is a later page of the entry already playing.
    /// On a hit the reading position advances, the entry's freshness is
    /// renewed, and the entry id plus the alignment score come back.
    fn absorb_into_active(
        &mut self,
        subtitles: &SubtitlesFile,
        text: &str,
        needle: &[char],
        now: Instant,
    ) -> Option<(SubtitleId, f64)> {
        let threshold = self.threshold;
        let active = self.active.as_mut()?;
        if now.saturating_duration_since(active.last_seen) > ACTIVE_WINDOW {
            return None;
        }

        let scorer = gr_rapidfuzz::fuzz::CachedPartialRatio::new(needle);
        let (score, start, end) = if needle.len() >= FREE_ALIGN_MIN_CHARS {
            // Long enough to speak for itself: anywhere in the unread region,
            // allowing a short tail no entry accounts for.
            active.align_unread(&scorer, needle, threshold, subtitles, text)?
        } else {
            // Too short to speak for itself — it has to land on the page on
            // screen or at the frontier. Take whichever fits better.
            let on_screen = active.align_in_with(
                &scorer,
                needle,
                active.cursor,
                active.cursor + needle.len() + ANCHOR_SLACK_CHARS,
                threshold,
            );
            let at_frontier = active.align_in_with(
                &scorer,
                needle,
                active.read_upto.saturating_sub(ANCHOR_SLACK_CHARS),
                active.read_upto + needle.len() + ANCHOR_SLACK_CHARS,
                threshold,
            );
            match (on_screen, at_frontier) {
                (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
                (hit, None) | (None, hit) => hit,
            }?
        };

        active.cursor = start.max(active.cursor);
        active.read_upto = end.max(active.read_upto);
        active.last_seen = now;
        Some((active.id.clone(), score))
    }

    /// Stores `outcome` as this detection's result. Only `NoMatch` goes into
    /// the same-text memo — see [`Self::last`].
    fn remember(
        &mut self,
        text: &str,
        outcome: MatchOutcome,
        started_at: Instant,
        fuzzy_score: f64,
    ) -> MatchResult {
        let fuzzy_ms = started_at.elapsed().as_secs_f64() * 1000.0;
        match &outcome {
            MatchOutcome::NoMatch => self.last = Some((text.to_owned(), outcome.clone())),
            _ => self.last = None,
        }
        MatchResult {
            outcome,
            fuzzy_ms,
            fuzzy_score,
        }
    }
}

impl Active {
    /// Opens an active entry for the detection that just fired it. The reading
    /// position starts at that detection's own span inside the entry, so a
    /// subtitle the session joined mid-way does not re-absorb the pages before
    /// it, and the frontier is already past the page on screen.
    fn opened_by(entry: &SubtitleEntry, needle: &[char], threshold: f64, now: Instant) -> Self {
        let normalized: Vec<char> = normalize(&entry.text).chars().collect();
        // A detection longer than the entry carries trailing content past the
        // line — the whole entry is on screen, so the frontier is its end.
        let (cursor, read_upto) = if needle.len() > normalized.len() {
            (0, normalized.len())
        } else {
            let alignment =
                gr_rapidfuzz::fuzz::partial_ratio_alignment(needle, &normalized, threshold * 100.0);
            (alignment.dest_start, alignment.dest_end)
        };
        Self {
            id: entry.id.clone(),
            normalized,
            cursor,
            read_upto,
            last_seen: now,
        }
    }

    /// Best alignment of `needle` in the unread region. When the whole
    /// detection misses, retries without its last one or two tokens — see
    /// [`without_trailing_tokens`] — so text glued on after the caption (a HUD
    /// label the capture region overhangs) does not turn a page into a new line.
    /// A complete different pack line takes priority over a trimmed alignment.
    fn align_unread(
        &self,
        scorer: &gr_rapidfuzz::fuzz::CachedPartialRatio<char>,
        needle: &[char],
        threshold: f64,
        subtitles: &SubtitlesFile,
        text: &str,
    ) -> Option<(f64, usize, usize)> {
        let unread = |scorer: &_, needle: &[char]| {
            self.align_in_with(
                scorer,
                needle,
                self.cursor,
                self.normalized.len(),
                threshold,
            )
        };
        unread(scorer, needle).or_else(|| {
            let alignment = without_trailing_tokens(needle).find_map(|core| {
                unread(&gr_rapidfuzz::fuzz::CachedPartialRatio::new(core), core)
            })?;
            // Only pay for the whole-line probe when trimming could swallow
            // a line. Normal continuations and misses keep their cheap path.
            let complete_other = subtitles
                .find_by_text_fuzzy(text, threshold)
                .is_some_and(|entry| entry.id != self.id);
            (!complete_other).then_some(alignment)
        })
    }

    /// Best alignment of `needle` within `normalized[from..to]`, as
    /// `(score, absolute start, absolute end)`. `None` when the window cannot
    /// hold the needle or nothing in it reaches `threshold`.
    ///
    /// Containment semantics: the whole detection has to sit inside the window,
    /// not merely overlap one of its ends.
    ///
    /// `scorer` is the caller-built [`gr_rapidfuzz::fuzz::CachedPartialRatio`];
    /// [`Self::absorb_into_active`] builds it once per detection and threads
    /// it through every alignment window — the short-needle branch runs two
    /// alignments against the same needle.
    fn align_in_with(
        &self,
        scorer: &gr_rapidfuzz::fuzz::CachedPartialRatio<char>,
        needle: &[char],
        from: usize,
        to: usize,
        threshold: f64,
    ) -> Option<(f64, usize, usize)> {
        let window = self.normalized.get(from..to.min(self.normalized.len()))?;
        if needle.len() > window.len() {
            return None;
        }
        let alignment = scorer.containment(window, threshold * 100.0)?;
        let score = alignment.score / 100.0;
        (score >= threshold).then(|| {
            (
                score,
                from + alignment.dest_start,
                from + alignment.dest_end,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The reported bug's pack, verbatim from the user's AC2 pack: the long
    /// line is `subtitle_0002220`, the decoy is `subtitle_0000828`.
    fn long_pack() -> SubtitlesFile {
        SubtitlesFile::parse(json!({
            "entries": [
                { "id": "short", "text": "Ale." },
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je znaleźć. Za nimi znajduje się skrzynia. Zabierz WSZYSTKO, co znajdziesz w środku. Sporo rzeczy może ci się wydać dziwnych, ale wszystkie są istotne. Zrozumiałeś?"
                },
            ],
        }))
        .unwrap()
    }

    /// The three pages the game wraps the long line into, as reported: the
    /// break falls mid-sentence, so page 3 opens on the lowercase `"ale"`.
    fn page_one() -> &'static str {
        "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi."
    }

    fn page_two() -> &'static str {
        "Skorzystaj ze swoich talentów, by je znaleźć. Za nimi znajduje się skrzynia. Zabierz WSZYSTKO, co znajdziesz w środku. Sporo rzeczy może ci się wydać dziwnych,"
    }

    /// The page that used to play `"Ale."`.
    fn page_three() -> &'static str {
        "ale wszystkie są istotne. Zrozumiałeś?"
    }

    fn matched_id(outcome: &MatchOutcome) -> Option<&str> {
        match outcome {
            MatchOutcome::Match { id, .. } => Some(id.as_str()),
            _ => None,
        }
    }

    #[test]
    fn fires_on_prefix_with_trailing_content() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "s1", "text": "Gdzie go znajdę?" },
                { "id": "s2", "text": "Ich czas" }
            ]
        }))
        .unwrap();
        let mut matcher = StartsWithMatcher::new(0.85);
        let result = matcher.on_text(&subtitles, "Ich czas jeszcze nie nadszedł", Instant::now());
        assert_eq!(matched_id(&result.outcome), Some("s2"));
    }

    #[test]
    fn cache_reuses_no_match() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [ { "id": "s1", "text": "Gdzie go znajdę?" } ]
        }))
        .unwrap();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let miss = matcher.on_text(&subtitles, "zupełnie obcy tekst", now);
        assert_eq!(miss.outcome, MatchOutcome::NoMatch);
        let cached_miss = matcher.on_text(&subtitles, "zupełnie obcy tekst", now);
        assert_eq!(cached_miss.outcome, MatchOutcome::NoMatch);
        assert_eq!(cached_miss.fuzzy_ms, 0.0);
        assert_eq!(cached_miss.fuzzy_score, 1.0);
    }

    #[test]
    fn repeated_identical_detection_does_not_replay_the_clip() {
        // The OCR emission gate only dedups inside a 2 s window, so a line that
        // stays on screen re-arrives. Caching the `Match` would replay it.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));

        let again = matcher.on_text(&subtitles, page_one(), now + Duration::from_secs(3));
        assert!(
            matches!(&again.outcome, MatchOutcome::Continuation { id } if id.as_str() == "long"),
            "a re-read of the playing line must not fire again; got {:?}",
            again.outcome,
        );
    }

    #[test]
    fn short_partial_page_capture_does_not_fire_the_coincidental_short_line() {
        // THE reported bug. `stable_frames = 0` lets the first frame of a
        // newly-rendering page through, so page 3 is captured as just its
        // opening word. `"Ale"` exact-matches the unrelated `"Ale."` entry
        // (score 1.0, zero length gap) and used to play its clip over the long
        // line still being spoken.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));
        let second = matcher.on_text(&subtitles, page_two(), now + Duration::from_secs(4));
        assert!(matches!(second.outcome, MatchOutcome::Continuation { .. }));

        let partial = matcher.on_text(&subtitles, "Ale", now + Duration::from_secs(8));
        assert!(
            matches!(&partial.outcome, MatchOutcome::Continuation { id } if id.as_str() == "long"),
            "a mid-render capture of page 3's first word must not play \"Ale.\"; got {:?}",
            partial.outcome,
        );
    }

    #[test]
    fn short_line_deep_inside_the_playing_entry_is_not_swallowed() {
        // The mirror-image failure. `"Ezio!"` normalizes to four chars that
        // occur inside the ordinary word `"znaleziona"`, in the middle of the
        // line being spoken. Content alone would call that a continuation and
        // silently drop a real subtitle; position is what says otherwise.
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "ezio", "text": "Ezio!" },
                {
                    "id": "long",
                    "text": "Abstergo chce wymienić Rajskie Jabłko. Umożliwi to znaleziona przez ciebie mapa. Inni Asasyni. zrobią, co w ich mocy. Ale."
                },
            ],
        }))
        .unwrap();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(
            &subtitles,
            "Abstergo chce wymienić Rajskie Jabłko. Umożliwi to znaleziona przez ciebie mapa. Inni Asasyni. zrobią, co w ich mocy. Ale.",
            now,
        );
        assert_eq!(matched_id(&first.outcome), Some("long"));

        let next = matcher.on_text(&subtitles, "Ezio!", now + Duration::from_secs(4));
        assert_eq!(
            matched_id(&next.outcome),
            Some("ezio"),
            "a real short line must play even while a long one is being spoken; got {:?}",
            next.outcome,
        );
    }

    #[test]
    fn short_line_still_matches_when_nothing_is_playing() {
        // The flip side: `"Ale."` is a real pack line. With no active entry to
        // absorb it, a capture of it must still play.
        let subtitles = long_pack();
        let mut matcher = StartsWithMatcher::new(0.85);
        let result = matcher.on_text(&subtitles, "Ale.", Instant::now());
        assert_eq!(matched_id(&result.outcome), Some("short"));
    }

    #[test]
    fn all_three_wrapped_pages_play_the_clip_exactly_once() {
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));

        for (offset, page) in [(4, page_two()), (8, page_three())] {
            let result = matcher.on_text(&subtitles, page, now + Duration::from_secs(offset));
            assert!(
                matches!(&result.outcome, MatchOutcome::Continuation { id } if id.as_str() == "long"),
                "page {page:?} must continue the playing line; got {:?}",
                result.outcome,
            );
        }
    }

    #[test]
    fn noisy_page_capture_still_continues_the_playing_line() {
        // OCR drops diacritics constantly (`był` reads as `byt`). The previous
        // design used exact substring containment here and fell through to the
        // scan on any such glyph slip.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));
        let second = matcher.on_text(&subtitles, page_two(), now + Duration::from_secs(4));
        assert!(matches!(second.outcome, MatchOutcome::Continuation { .. }));

        let noisy = matcher.on_text(
            &subtitles,
            "ale wszystkie sa istotne. Zrozumiales?",
            now + Duration::from_secs(8),
        );
        assert!(
            matches!(&noisy.outcome, MatchOutcome::Continuation { id } if id.as_str() == "long"),
            "a noisy page capture must continue, not re-match; got {:?}",
            noisy.outcome,
        );
    }

    #[test]
    fn tail_only_page_continues_even_when_a_page_was_never_captured() {
        // Page 2 is missed entirely (a dropped frame, a backed-off capture
        // tick). Page 3 still carries enough text to identify itself without
        // help from the reading frontier.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));

        let tail = matcher.on_text(&subtitles, page_three(), now + Duration::from_secs(8));
        assert!(
            matches!(&tail.outcome, MatchOutcome::Continuation { id } if id.as_str() == "long"),
            "the wrapped tail must continue the playing line, not fire \"Ale.\"; got {:?}",
            tail.outcome,
        );
    }

    #[test]
    fn active_window_expires_so_old_lines_do_not_swallow_new_ones() {
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);
        let _ = matcher.on_text(&subtitles, page_one(), now);

        let outside = matcher.on_text(
            &subtitles,
            page_three(),
            now + ACTIVE_WINDOW + Duration::from_secs(1),
        );
        assert_eq!(
            matched_id(&outside.outcome),
            Some("long"),
            "past the window the scan runs again and the line may replay",
        );
    }

    #[test]
    fn a_same_text_continuation_memo_still_re_checks_the_window_on_replay() {
        // Regression for a stale-memo bug: `remember()` used to cache
        // `Continuation` outcomes too, so an identical detection re-arriving
        // after the entry's `ACTIVE_WINDOW` expired short-circuited on the
        // memo instead of going back through `absorb_into_active`'s expiry
        // check — silently dropping a subtitle that should have replayed.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let first = matcher.on_text(&subtitles, page_one(), now);
        assert_eq!(matched_id(&first.outcome), Some("long"));

        // Absorbed as a continuation well inside the window — this is what
        // populates the same-text memo.
        let absorbed_at = now + Duration::from_secs(25);
        let continuation = matcher.on_text(&subtitles, page_three(), absorbed_at);
        assert!(matches!(
            &continuation.outcome,
            MatchOutcome::Continuation { id } if id.as_str() == "long"
        ));

        // The identical text re-arrives after `ACTIVE_WINDOW` has elapsed
        // since it was last absorbed. A fresh evaluation re-scans and may
        // replay the line; a cached `Continuation` would wrongly swallow it.
        let replay_at = absorbed_at + ACTIVE_WINDOW + Duration::from_secs(1);
        let replay = matcher.on_text(&subtitles, page_three(), replay_at);
        assert_eq!(
            matched_id(&replay.outcome),
            Some("long"),
            "an identical detection past the window must re-scan, not replay a stale memo; got {:?}",
            replay.outcome,
        );
    }

    #[test]
    fn unrelated_next_line_matches_normally() {
        let subtitles = SubtitlesFile::parse(json!({
            "entries": [
                {
                    "id": "long",
                    "text": "Nie ma czasu! Słuchaj uważnie: wróć do domu. W moim gabinecie znajdują się ukryte drzwi. Skorzystaj ze swoich talentów, by je znaleźć."
                },
                { "id": "next", "text": "Całkiem inna kwestia na następny dzień." },
            ],
        }))
        .unwrap();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);
        let _ = matcher.on_text(&subtitles, "Nie ma czasu! Słuchaj", now);

        let next = matcher.on_text(
            &subtitles,
            "Całkiem inna kwestia na następny dzień.",
            now + Duration::from_millis(10),
        );
        assert_eq!(matched_id(&next.outcome), Some("next"));
    }

    #[test]
    fn cursor_only_moves_forward_through_the_line() {
        // Pages arrive in reading order, so the search window shrinks
        // monotonically. Feeding page 3 then page 1 must not walk backwards:
        // page 1 no longer aligns in the unread region, so it re-scans.
        let subtitles = long_pack();
        let now = Instant::now();
        let mut matcher = StartsWithMatcher::new(0.85);

        let _ = matcher.on_text(&subtitles, page_one(), now);
        let third = matcher.on_text(&subtitles, page_three(), now + Duration::from_secs(4));
        assert!(matches!(third.outcome, MatchOutcome::Continuation { .. }));

        let cursor = matcher.active.as_ref().expect("active entry").cursor;
        let second = matcher.on_text(&subtitles, page_two(), now + Duration::from_secs(6));
        assert!(
            matcher.active.as_ref().expect("active entry").cursor >= cursor,
            "the reading cursor must never move backwards; got {second:?}",
        );
    }

    #[test]
    fn blank_detection_is_no_match() {
        let subtitles = long_pack();
        let mut matcher = StartsWithMatcher::new(0.85);
        let result = matcher.on_text(&subtitles, "   ", Instant::now());
        assert_eq!(result.outcome, MatchOutcome::NoMatch);
    }
}
