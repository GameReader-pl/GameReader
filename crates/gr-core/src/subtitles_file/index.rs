use super::alphabet::Alphabet;
use super::length_index;
use super::rows::Rows;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Index {
    Compact(Alphabet, Rows<u8>),
    Unicode(Rows<char>),
}

impl Index {
    pub(super) fn build(normalized: &[impl AsRef<str>]) -> Self {
        let lengths: Vec<_> = normalized
            .iter()
            .map(|line| line.as_ref().chars().count())
            .collect();
        let (original, starts) = length_index::length_index(&lengths);
        let mut offsets = Vec::with_capacity(normalized.len() + 1);
        offsets.push(0u32);
        let mut total = 0usize;
        for &index in &original {
            total += lengths[index as usize];
            offsets.push(u32::try_from(total).expect("subtitle character arena overflow"));
        }

        let mut alphabet = Alphabet::default();
        let mut bytes = Vec::with_capacity(total);
        for &index in &original {
            for ch in normalized[index as usize].as_ref().chars() {
                let Some(code) = alphabet.insert(ch) else {
                    // More than 255 distinct symbols. Preserve every scalar and
                    // reuse the same row layout for the wide scorer.
                    drop(bytes);
                    let mut chars = Vec::with_capacity(total);
                    for &index in &original {
                        chars.extend(normalized[index as usize].as_ref().chars());
                    }
                    return Self::Unicode(Rows::new(chars, offsets, original, starts));
                };
                bytes.push(code);
            }
        }
        Self::Compact(alphabet, Rows::new(bytes, offsets, original, starts))
    }

    pub(super) fn unpack(&self) -> Vec<String> {
        match self {
            Self::Compact(alphabet, rows) => rows.unpack(|&byte| alphabet.decode(byte)),
            Self::Unicode(rows) => rows.unpack(|&ch| ch),
        }
    }

    pub(super) fn heap_bytes(&self) -> usize {
        match self {
            Self::Compact(alphabet, rows) => alphabet.heap_bytes() + rows.heap_bytes(),
            Self::Unicode(rows) => rows.heap_bytes(),
        }
    }
}
