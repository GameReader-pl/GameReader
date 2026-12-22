use super::PrefixHit;
#[derive(Clone, Copy)]
pub(super) struct ScanCandidate<'a, T> {
    pub(super) score: f64,
    pub(super) index: usize,
    pub(super) normalized: &'a [T],
    pub(super) coverage: f64,
}

impl<T> From<ScanCandidate<'_, T>> for PrefixHit {
    fn from(candidate: ScanCandidate<'_, T>) -> Self {
        Self {
            score: candidate.score,
            index: candidate.index,
            coverage: candidate.coverage,
        }
    }
}

#[derive(Default)]
pub(super) struct TopCandidates<'a, T> {
    pub(super) best: Option<ScanCandidate<'a, T>>,
    pub(super) rival: Option<ScanCandidate<'a, T>>,
}

impl<'a, T: Copy + Eq> TopCandidates<'a, T> {
    pub(super) fn from_candidate(candidate: ScanCandidate<'a, T>) -> Self {
        Self {
            best: Some(candidate),
            rival: None,
        }
    }

    pub(super) fn merge(mut self, other: Self) -> Self {
        if let Some(candidate) = other.best {
            self.add(candidate);
        }
        if let Some(candidate) = other.rival {
            self.add(candidate);
        }
        self
    }

    fn add(&mut self, candidate: ScanCandidate<'a, T>) {
        let Some(best) = self.best else {
            self.best = Some(candidate);
            return;
        };
        if candidate.normalized == best.normalized {
            if is_better_candidate(candidate, best) {
                self.best = Some(candidate);
            }
            return;
        }
        if is_better_candidate(candidate, best) {
            let previous_rival = self.rival.take();
            self.best = Some(candidate);
            self.add_rival(best);
            if let Some(previous_rival) = previous_rival {
                self.add_rival(previous_rival);
            }
        } else {
            self.add_rival(candidate);
        }
    }

    fn add_rival(&mut self, candidate: ScanCandidate<'a, T>) {
        if self
            .best
            .is_some_and(|best| best.normalized == candidate.normalized)
        {
            return;
        }
        match self.rival {
            None => self.rival = Some(candidate),
            Some(rival) if candidate.normalized == rival.normalized => {
                if is_better_candidate(candidate, rival) {
                    self.rival = Some(candidate);
                }
            }
            Some(rival) if is_better_candidate(candidate, rival) => {
                self.rival = Some(candidate);
            }
            Some(_) => {}
        }
    }
}

fn is_better_candidate<T>(candidate: ScanCandidate<'_, T>, other: ScanCandidate<'_, T>) -> bool {
    candidate.score > other.score
        || (candidate.score == other.score && candidate.index < other.index)
}
