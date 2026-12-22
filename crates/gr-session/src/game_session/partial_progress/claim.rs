use std::time::Instant;

use gr_core::{
    subtitle_fragment_range, subtitle_phrase_range_in, DetectedSubtitle, SegmentHit, SubtitleId,
};

use super::super::MATCH_SIMILARITY;
use super::{PartialProgress, ACTIVE_WINDOW};

impl PartialProgress {
    /// An utterance still being read that owns this fragment, although the
    /// stateless pack lookup resolved it to `hit`. The last page of a long line
    /// is often also the middle of a shorter, unrelated entry (`pole bitwy.`).
    /// The joined matcher settles this before its pack scan; tracked lines have
    /// no such step, so it happens here. The resolved entry retains ownership
    /// of its known lifetimes and forward progress. A stale reading of that
    /// entry alone does not block another utterance's claim.
    pub(in crate::game_session) fn claim(
        &mut self,
        detected: &DetectedSubtitle,
        hit: &SegmentHit,
        now: Instant,
        replayed: impl Fn(&SubtitleId) -> bool,
    ) -> Option<SubtitleId> {
        self.readings
            .retain(|reading| now.saturating_duration_since(reading.last_seen) <= ACTIVE_WINDOW);
        if self.readings.iter().any(|reading| {
            reading.id == hit.id
                && reading.roi == detected.roi_name
                && (replayed(&hit.id)
                    || subtitle_fragment_range(&detected.text, &reading.text, MATCH_SIMILARITY)
                        .is_some_and(|range| range.start > reading.cursor))
        }) {
            return None;
        }
        let (index, range, repeated_final_page) = self
            .readings
            .iter()
            .enumerate()
            .filter(|(_, reading)| reading.id != hit.id && reading.roi == detected.roi_name)
            .filter_map(|(index, reading)| {
                let replay = replayed(&reading.id);
                let range =
                    subtitle_fragment_range(&detected.text, &reading.text, MATCH_SIMILARITY)?;
                // A repeated fragment can be both part of the consumed page
                // and its final unread word, even in a two-page utterance.
                let consumed = subtitle_phrase_range_in(
                    &detected.text,
                    &reading.text,
                    reading.cursor..reading.read_upto,
                )
                .is_some_and(|previous| previous.end < reading.read_upto);
                let at_frontier = consumed
                    .then(|| {
                        subtitle_phrase_range_in(
                            &detected.text,
                            &reading.text,
                            reading.read_upto..usize::MAX,
                        )
                        .filter(|next| next.start <= reading.read_upto + 1)
                    })
                    .flatten();
                let repeated = at_frontier.is_some();
                let range = at_frontier.unwrap_or(range);
                reading
                    .continued_by(&range, replay)
                    .then_some((index, range, repeated))
            })
            .max_by_key(|(index, _, _)| self.readings[*index].last_seen)?;
        let whole_line =
            subtitle_fragment_range(&hit.text, &detected.text, MATCH_SIMILARITY).is_some();
        // A final page may also be a complete short pack entry. Claim it only
        // at the next word of an unfinished utterance, with either recognition
        // noise, proven page progress or a repeated word at the unread frontier.
        // Once claimed, that lifetime also anchors its corrected readings.
        let reading = &self.readings[index];
        let final_page = (hit.score < 1.0 || reading.advanced || repeated_final_page)
            && range.start >= reading.read_upto
            && range.start <= reading.read_upto + 1
            && subtitle_fragment_range(&reading.text, &reading.text, 1.0)
                .is_some_and(|whole| range.end == whole.end && reading.read_upto < whole.end);
        let known_tail = range.start > 0
            && range.start == reading.cursor
            && range.end == reading.read_upto
            && replayed(&reading.id);
        if whole_line && !known_tail && !final_page {
            return None;
        }
        let reading = &mut self.readings[index];
        tracing::trace!(
            playing = ?reading.id,
            resolved = ?hit.id,
            roi = ?detected.roi_name,
            confirmed_page_progress = reading.advanced,
            repeated_final_page,
            fragment_start = range.start,
            fragment_end = range.end,
            "fragment belongs to the playing utterance, not its stateless match"
        );
        reading.advanced |= range.start > reading.cursor;
        reading.cursor = reading.cursor.max(range.start);
        reading.read_upto = reading.read_upto.max(range.end);
        reading.last_seen = now;
        Some(reading.id.clone())
    }
}
