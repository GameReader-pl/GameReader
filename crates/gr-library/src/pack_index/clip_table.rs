use std::collections::HashMap;

use gr_core::{SessionError, SubtitleEntry, SubtitleId};
use serde::{Deserialize, Serialize};

use super::{AudioRecord, ClipCompression, ClipLocation, SubtitleRecord};

#[cfg(test)]
#[path = "clip_table_tests.rs"]
mod tests;

/// The columns are in lexical clip ID order. Each key references a subtitle
/// row, or (after the last row) an audio-only ID. Offsets and sizes stay 64-bit.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ClipTable {
    keys: Box<[u32]>,
    offsets: Box<[u64]>,
    sizes: Box<[u64]>,
    methods: Box<[ClipCompression]>,
    extra_ids: Vec<String>,
}

impl ClipTable {
    pub(super) fn build<S: AsRef<str>>(
        subtitles: &[SubtitleRecord<S>],
        mut audio: Vec<AudioRecord>,
    ) -> Result<Self, SessionError> {
        let too_many = || SessionError::Load("too many clip IDs for pack index".into());
        u32::try_from(subtitles.len()).map_err(|_| too_many())?;
        let rows: HashMap<_, _> = subtitles
            .iter()
            .enumerate()
            .map(|(i, row)| (row.id.as_ref(), i as u32))
            .collect();

        // The old map kept the last ZIP entry when a name appeared twice.
        audio.reverse();
        audio.sort_by(|a, b| a.id.cmp(&b.id));
        audio.dedup_by(|a, b| a.id == b.id);
        let n = audio.len();
        let mut keys = Vec::with_capacity(n);
        let mut offsets = Vec::with_capacity(n);
        let mut sizes = Vec::with_capacity(n);
        let mut methods = Vec::with_capacity(n);
        let mut extra_ids = Vec::new();
        for record in audio {
            let key = if let Some(&row) = rows.get(record.id.as_str()) {
                row
            } else {
                let key = subtitles
                    .len()
                    .checked_add(extra_ids.len())
                    .ok_or_else(too_many)?;
                extra_ids.push(record.id);
                u32::try_from(key).map_err(|_| too_many())?
            };
            keys.push(key);
            offsets.push(record.location.data_start);
            sizes.push(record.location.compressed_size);
            methods.push(record.location.compression);
        }
        Ok(Self {
            keys: keys.into_boxed_slice(),
            offsets: offsets.into_boxed_slice(),
            sizes: sizes.into_boxed_slice(),
            methods: methods.into_boxed_slice(),
            extra_ids,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    pub(super) fn valid<S: AsRef<str>>(&self, subtitles: &[SubtitleRecord<S>]) -> bool {
        if self.len() != self.offsets.len()
            || self.len() != self.sizes.len()
            || self.len() != self.methods.len()
        {
            return false;
        }
        let mut previous = None;
        for &key in &self.keys {
            let key = key as usize;
            let id = if let Some(row) = subtitles.get(key) {
                row.id.as_ref()
            } else if let Some(id) = self.extra_ids.get(key - subtitles.len()) {
                id.as_str()
            } else {
                return false;
            };
            if previous.is_some_and(|last| last >= id) {
                return false;
            }
            previous = Some(id);
        }
        true
    }

    pub(crate) fn get(&self, entries: &[SubtitleEntry], id: &SubtitleId) -> Option<ClipLocation> {
        let i = self
            .keys
            .binary_search_by(|&key| {
                let key = key as usize;
                let candidate = match entries.get(key) {
                    Some(entry) => entry.id.as_str(),
                    None => self.extra_ids[key - entries.len()].as_str(),
                };
                candidate.cmp(id.as_str())
            })
            .ok()?;
        Some(ClipLocation {
            data_start: self.offsets[i],
            compressed_size: self.sizes[i],
            compression: self.methods[i],
        })
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        self.keys.len() * size_of::<u32>()
            + (self.offsets.len() + self.sizes.len()) * size_of::<u64>()
            + self.methods.len() * size_of::<ClipCompression>()
            + self.extra_ids.capacity() * size_of::<String>()
            + self.extra_ids.iter().map(String::capacity).sum::<usize>()
    }
}
