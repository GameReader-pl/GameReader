use std::sync::Arc;
use std::time::Instant;

use super::{emission_start, short_reading::needs_confirmation, TrackedEmission, TrackedLine};

pub(super) fn collect_runs(
    lines: &mut [TrackedLine],
    present: &[Option<usize>],
    coalesce: u8,
    now: Instant,
) -> Vec<TrackedEmission> {
    let mut on_screen: Vec<(usize, usize)> = present
        .iter()
        .enumerate()
        .filter_map(|(idx, order)| order.map(|order| (order, idx)))
        .collect();
    on_screen.sort_unstable();

    // A stable companion is context only when a currently visible member of
    // its original run needs publishing. Never resurrect an absent OCR line.
    let include: Vec<bool> = lines
        .iter()
        .map(|line| {
            !line.emitted
                || line.emission_group.as_ref().is_some_and(|group| {
                    on_screen.iter().any(|&(_, idx)| {
                        !lines[idx].emitted
                            && lines[idx]
                                .emission_group
                                .as_ref()
                                .is_some_and(|other| Arc::ptr_eq(group, other))
                    })
                })
        })
        .collect();

    let mut runs: Vec<Vec<usize>> = Vec::new();
    for (_, idx) in on_screen {
        if !include[idx] {
            runs.push(Vec::new());
            continue;
        }
        match runs.last_mut() {
            Some(run) => run.push(idx),
            None => runs.push(vec![idx]),
        }
    }

    let mut emissions = Vec::new();
    for run in runs {
        if run.is_empty() {
            continue;
        }
        // Long-lived context cannot prematurely settle a changing reading or
        // produce an emission by itself when another row separates the group.
        let settled = run.iter().any(|&idx| {
            !lines[idx].emitted
                && lines[idx].seen > coalesce.max(u8::from(needs_confirmation(&lines[idx].line)))
        });
        let short_confirmed = run.iter().all(|&idx| {
            lines[idx].emitted || !needs_confirmation(&lines[idx].line) || lines[idx].seen > 1
        });
        // Keep pending rows together even if a short member needs another frame.
        let group = if run.iter().all(|&idx| !lines[idx].published) {
            run.iter()
                .find_map(|&idx| lines[idx].emission_group.clone())
                .unwrap_or_else(|| Arc::new(()))
        } else {
            Arc::new(())
        };
        for &idx in &run {
            lines[idx]
                .emission_group
                .get_or_insert_with(|| group.clone());
        }
        if !settled || !short_confirmed {
            continue;
        }
        let first_reading = !run.iter().any(|&idx| lines[idx].published);
        let (first_seen, timing) = emission_start(run.iter().map(|&idx| &lines[idx]), now);
        let line_lifetimes = run.iter().map(|&idx| lines[idx].lifetime.clone()).collect();
        let lines_out = run
            .into_iter()
            .map(|idx| {
                let line = &mut lines[idx];
                line.emitted = true;
                line.published = true;
                line.line.clone()
            })
            .collect();
        emissions.push(TrackedEmission {
            lines: lines_out,
            first_reading,
            line_lifetimes,
            first_seen,
            timing,
        });
    }
    emissions
}
