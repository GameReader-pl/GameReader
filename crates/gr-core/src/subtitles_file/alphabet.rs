use std::collections::HashMap;

// Bound the dense table even when a short line contains a high Unicode scalar.
const DENSE_LIMIT: usize = 2048;

/// Pack-local character IDs. Zero represents any character absent from the pack.
/// Comparing a query against a row can never equate two such unknown characters.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Alphabet {
    codes: Vec<u8>,
    sparse: HashMap<char, u8>,
    symbols: Vec<char>,
}

impl Alphabet {
    pub(super) fn insert(&mut self, ch: char) -> Option<u8> {
        let i = ch as usize;
        let code = if i < DENSE_LIMIT {
            if i >= self.codes.len() {
                self.codes.resize(i + 1, 0);
            }
            &mut self.codes[i]
        } else {
            self.sparse.entry(ch).or_default()
        };
        if *code == 0 {
            *code = u8::try_from(self.symbols.len() + 1).ok()?;
            self.symbols.push(ch);
        }
        Some(*code)
    }

    pub(super) fn code(&self, ch: char) -> u8 {
        self.codes
            .get(ch as usize)
            .or_else(|| self.sparse.get(&ch))
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn encode(&self, chars: impl Iterator<Item = char>) -> Vec<u8> {
        chars.map(|ch| self.code(ch)).collect()
    }

    pub(super) fn decode(&self, code: u8) -> char {
        self.symbols[usize::from(code) - 1]
    }

    /// Like [`Self::decode`], for a code that may be unassigned.
    pub(super) fn symbol(&self, code: u8) -> Option<char> {
        self.symbols.get(usize::from(code).checked_sub(1)?).copied()
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.codes.capacity()
            + self.symbols.capacity() * size_of::<char>()
            + self.sparse.capacity() * size_of::<(char, u8)>()
    }
}
