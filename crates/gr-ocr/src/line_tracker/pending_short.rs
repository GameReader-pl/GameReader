use std::sync::Arc;
use std::time::Instant;

use super::{
    emission_start,
    short_reading::{needs_confirmation, same_candidate},
    RoiLineTracker, TrackedEmission, TrackedLine,
};
use crate::types::OcrTextLine;

fn take_run(run: &mut [&mut TrackedLine], now: Instant) -> TrackedEmission {
    let first_reading = !run.iter().any(|line| line.published);
    let (first_seen, timing) = emission_start(run.iter().map(|line| &**line), now);
    let group = Arc::new(());
    let line_lifetimes = run.iter().map(|line| line.lifetime.clone()).collect();
    let lines = run
        .iter_mut()
        .map(|line| {
            line.emitted = true;
            line.published = true;
            line.emission_group.get_or_insert_with(|| group.clone());
            line.line.clone()
        })
        .collect();
    TrackedEmission {
        lines,
        first_reading,
        line_lifetimes,
        first_seen,
        timing,
    }
}

// Flush a withheld caption before mutating any row of the next frame. Its
// members must come from one coherent reading, including long companions.
pub(super) fn before_frame(
    lines: &mut [TrackedLine],
    frame: &[OcrTextLine],
    threshold: f64,
    coalesce: u8,
    now: Instant,
) -> Vec<TrackedEmission> {
    if coalesce != 0 {
        return Vec::new();
    }
    let mut groups: Vec<Arc<()>> = Vec::new();
    for line in lines
        .iter()
        .filter(|line| !line.emitted && line.missing == 0 && needs_confirmation(&line.line))
    {
        if let Some(group) = &line.emission_group {
            if !groups.iter().any(|other| Arc::ptr_eq(group, other)) {
                groups.push(group.clone());
            }
        }
    }
    let mut emissions = Vec::new();
    for group in groups {
        let in_group = |line: &TrackedLine| {
            line.missing == 0
                && line
                    .emission_group
                    .as_ref()
                    .is_some_and(|other| Arc::ptr_eq(&group, other))
        };
        let changed = lines.iter().filter(|line| in_group(line)).any(|line| {
            !frame
                .iter()
                .any(|incoming| same_candidate(&line.line, incoming, threshold))
        });
        if changed {
            let mut run: Vec<_> = lines.iter_mut().filter(|line| in_group(line)).collect();
            run.sort_by_key(|line| line.order);
            emissions.push(take_run(&mut run, now));
        }
    }
    emissions.sort_by_key(|emission| {
        lines
            .iter()
            .find(|line| Arc::ptr_eq(&line.lifetime, &emission.line_lifetimes[0]))
            .map_or(usize::MAX, |line| line.order)
    });
    emissions
}

// A one-frame caption must not disappear while waiting for confirmation.
// Flush all withheld rows, preserving contiguous runs and dialog order.
pub(super) fn disappeared(
    lines: &mut [TrackedLine],
    coalesce: u8,
    now: Instant,
) -> Vec<TrackedEmission> {
    if coalesce != 0 {
        return Vec::new();
    }
    let groups: Vec<_> = lines
        .iter()
        .filter(|line| line.missing == 1 && !line.emitted)
        .filter_map(|line| line.emission_group.clone())
        .collect();
    let mut pending: Vec<_> = lines
        .iter_mut()
        .filter(|line| {
            (line.missing == 1 && !line.emitted)
                || (line.missing <= 1
                    && line.emitted
                    && line.emission_group.as_ref().is_some_and(|group| {
                        groups.iter().any(|pending| Arc::ptr_eq(group, pending))
                    }))
        })
        .collect();
    pending.sort_by_key(|line| line.order);
    pending
        .chunk_by_mut(|a, b| b.order == a.order + 1)
        .map(|run| take_run(run, now))
        .collect()
}

impl RoiLineTracker {
    /// `true` while a short line read once is waiting for its confirming
    /// reading: a boxed line with fewer than `FREE_ALIGN_MIN_CHARS`
    /// alphanumeric characters is emitted only once a second frame shows it. The live pipeline uses this to request that frame early
    /// instead of waiting a full capture interval for it.
    ///
    /// Only the first wait counts (`seen == 1`), so a line held back for
    /// another reason does not keep requesting extra frames. A configured
    /// coalescing window counts frames, so it is not shortened this way.
    #[must_use]
    pub fn awaiting_confirmation(&self) -> bool {
        self.config.coalesce_frames == 0
            && self.lines.iter().any(|line| {
                !line.emitted
                    && line.missing == 0
                    && line.seen == 1
                    && needs_confirmation(&line.line)
            })
    }
}
