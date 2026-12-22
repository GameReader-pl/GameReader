use std::ops::Range;
use std::time::{Duration, Instant};

use gr_core::{
    subtitle_fragment_range, DetectedSubtitle, SegmentHit, SubtitleId, ANCHOR_SLACK_CHARS,
    FREE_ALIGN_MIN_CHARS,
};

// Like the joined StartsWith matcher, retain unfinished utterances briefly
// after their original visual lines disappear. Multiple speakers can overlap.
const ACTIVE_WINDOW: Duration = Duration::from_secs(30);
const MAX_READINGS: usize = 32;

mod claim;

#[derive(Debug)]
struct Reading {
    id: SubtitleId,
    /// Pack text of the utterance, to align later fragments against.
    text: String,
    roi: Option<String>,
    /// Where the last recognized fragment started and ended, in normalized chars.
    cursor: usize,
    read_upto: usize,
    // A second distinct page has confirmed forward progress in this utterance.
    advanced: bool,
    last_seen: Instant,
}

impl Reading {
    /// Whether a fragment aligned at `range` is the next page of this
    /// utterance. Same proof as `StartsWithMatcher`'s active entry: enough text
    /// speaks for itself, a short fragment must also sit where reading left off.
    fn continued_by(&self, range: &Range<usize>, replayed: bool) -> bool {
        let anchored = range.start.abs_diff(self.read_upto) <= ANCHOR_SLACK_CHARS
            || (range.start >= self.cursor
                && range.start <= self.cursor + range.len() + ANCHOR_SLACK_CHARS);
        (range.len() >= FREE_ALIGN_MIN_CHARS || anchored) && (range.start > self.cursor || replayed)
    }
}

#[derive(Debug, Default)]
pub(super) struct PartialProgress {
    readings: Vec<Reading>,
}

impl PartialProgress {
    pub(super) fn observe(
        &mut self,
        detected: &DetectedSubtitle,
        hit: &SegmentHit,
        now: Instant,
        replay: bool,
    ) -> bool {
        self.readings
            .retain(|reading| now.saturating_duration_since(reading.last_seen) <= ACTIVE_WINDOW);
        let Some(range) =
            subtitle_fragment_range(&detected.text, &hit.text, super::MATCH_SIMILARITY)
        else {
            return false;
        };
        if let Some(reading) = self
            .readings
            .iter_mut()
            .find(|reading| reading.id == hit.id && reading.roi == detected.roi_name)
        {
            // A new tracker identity is still a continuation when it moves
            // forward within this utterance. A fresh repeat of its opening
            // (including two identical greetings) must remain playable.
            let continuation = range.start > reading.cursor;
            if continuation {
                reading.advanced = true;
                tracing::trace!(
                    subtitle_id = ?hit.id,
                    roi = ?detected.roi_name,
                    previous_start = reading.cursor,
                    fragment_start = range.start,
                    fragment_end = range.end,
                    "tracked subtitle advances within playing utterance"
                );
            }
            if replay || continuation {
                reading.cursor = reading.cursor.max(range.start);
                reading.read_upto = reading.read_upto.max(range.end);
            } else {
                reading.advanced = false;
                reading.cursor = range.start;
                reading.read_upto = range.end;
            }
            reading.last_seen = now;
            return continuation;
        }
        if self.readings.len() == MAX_READINGS {
            let oldest = self
                .readings
                .iter()
                .enumerate()
                .min_by_key(|(_, reading)| reading.last_seen)
                .map(|(index, _)| index)
                .unwrap_or(0);
            self.readings.swap_remove(oldest);
        }
        self.readings.push(Reading {
            id: hit.id.clone(),
            text: hit.text.clone(),
            roi: detected.roi_name.clone(),
            cursor: range.start,
            read_upto: range.end,
            advanced: false,
            last_seen: now,
        });
        false
    }
}

#[cfg(test)]
mod tests;
