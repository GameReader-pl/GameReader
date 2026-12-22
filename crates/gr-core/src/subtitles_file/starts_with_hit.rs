/// Longest run, then highest score, smallest length gap and lowest pack index.
#[derive(Clone, Copy)]
pub(super) struct StartsWithHit {
    pub(super) common: usize,
    pub(super) score: f64,
    pub(super) len_diff: usize,
    pub(super) index: usize,
}

impl StartsWithHit {
    pub(super) fn beats(&self, other: &Self) -> bool {
        self.common > other.common
            || (self.common == other.common
                && (self.score > other.score
                    || (self.score == other.score
                        && (self.len_diff < other.len_diff
                            || (self.len_diff == other.len_diff && self.index < other.index)))))
    }
}
