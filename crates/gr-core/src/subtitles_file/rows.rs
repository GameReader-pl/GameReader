use std::ops::Range;

use rayon::prelude::*;

/// All scan paths walk contiguous rows, shortest first. Only the original
/// pack index participates in tie-breaking and public results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rows<T> {
    symbols: Box<[T]>,
    offsets: Box<[u32]>,
    original: Box<[u32]>,
    starts: Box<[u32]>,
    sorted: Box<[u32]>,
}

impl<T: Ord> Rows<T> {
    pub(super) fn new(
        symbols: Vec<T>,
        offsets: Vec<u32>,
        original: Box<[u32]>,
        starts: Box<[u32]>,
    ) -> Self
    where
        T: Sync,
    {
        let n = u32::try_from(original.len()).expect("subtitle entry index overflow");
        let mut rows = Self {
            symbols: symbols.into_boxed_slice(),
            offsets: offsets.into_boxed_slice(),
            original,
            starts,
            sorted: Box::default(),
        };
        // Codes follow first occurrence, so sort and search using the same
        // encoded slices. Equal rows are already ordered by original index.
        let mut sorted: Vec<_> = (0..n).collect();
        let sort = |group: &mut [u32]| {
            group.sort_unstable_by(|&a, &b| {
                rows.get(a as usize)
                    .cmp(rows.get(b as usize))
                    .then(a.cmp(&b))
            });
        };
        // Exact lookups only compare equal-length rows. Sort each band independently.
        if n >= 16_384 {
            sorted
                .par_chunk_by_mut(|&a, &b| rows.get(a as usize).len() == rows.get(b as usize).len())
                .for_each(sort);
        } else {
            for pair in rows.starts.windows(2) {
                sort(&mut sorted[pair[0] as usize..pair[1] as usize]);
            }
        }
        rows.sorted = sorted.into_boxed_slice();
        rows
    }

    pub(super) fn len(&self) -> usize {
        self.original.len()
    }

    pub(super) fn original(&self, row: usize) -> usize {
        self.original[row] as usize
    }

    pub(super) fn get(&self, row: usize) -> &[T] {
        &self.symbols[self.offsets[row] as usize..self.offsets[row + 1] as usize]
    }

    pub(super) fn band(&self, min: usize, max: usize) -> Range<usize> {
        let last = self.starts.len() - 1;
        let start = self.starts[min.min(last)] as usize;
        let end = self.starts[max.saturating_add(1).min(last)] as usize;
        start..end.max(start)
    }

    pub(super) fn exact_group<'a>(&'a self, needle: &'a [T]) -> impl Iterator<Item = usize> + 'a {
        let band = &self.sorted[self.band(needle.len(), needle.len())];
        let lo = band.partition_point(|&row| self.get(row as usize) < needle);
        band[lo..]
            .iter()
            .take_while(move |&&row| self.get(row as usize) == needle)
            .map(|&row| self.original(row as usize))
    }

    pub(super) fn unpack(&self, decode: impl Fn(&T) -> char) -> Vec<String> {
        let mut normalized = vec![String::new(); self.len()];
        for row in 0..self.len() {
            normalized[self.original(row)] = self.get(row).iter().map(&decode).collect();
        }
        normalized
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.symbols.len() * size_of::<T>()
            + (self.offsets.len() + self.original.len() + self.starts.len() + self.sorted.len())
                * size_of::<u32>()
    }
}
