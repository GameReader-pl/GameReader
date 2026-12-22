//! `CharSet<CharT>` — fixed membership table used by `partial_ratio` to
//! filter candidate windows of `s2` before invoking the cached Indel
//! similarity. For `CharT = u8` we use a `[bool; 256]` table; for any wider
//! character type we fall back to a `BTreeSet`. The C++ code uses
//! `std::unordered_set` for the wide variant and `std::array<bool, 256>` for
//! the byte variant.

use std::collections::BTreeSet;

use crate::details::pattern_match_vector::ToKey;

/// `CharSet<u8>` uses a fixed `[bool; 256]` table; `CharSet<char>` /
/// `CharSet<u32>` use a `BTreeSet<CharT>` keyed by the typed value but the
/// `find` API probes via `ToKey` so the caller can use any char-like input.
#[derive(Clone, Debug)]
pub struct CharSet<CharT: Copy + Ord + ToKey> {
    bytes: Option<[bool; 256]>,
    set: Option<BTreeSet<CharT>>,
}

impl<CharT: Copy + Ord + ToKey> Default for CharSet<CharT> {
    fn default() -> Self {
        if std::mem::size_of::<CharT>() == 1 {
            Self {
                bytes: Some([false; 256]),
                set: None,
            }
        } else {
            Self {
                bytes: None,
                set: Some(BTreeSet::new()),
            }
        }
    }
}

impl<CharT: Copy + Ord + ToKey> CharSet<CharT> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, ch: CharT) {
        if let Some(bytes) = self.bytes.as_mut() {
            if let Ok(idx) = u8::try_from(ch.to_key()) {
                bytes[idx as usize] = true;
            }
        } else if let Some(set) = self.set.as_mut() {
            set.insert(ch);
        }
    }

    /// Membership check — generic over the probe type so the caller can pass
    /// either `u8` (ASCII fast path) or `char` (Unicode).
    pub fn find<Other: ToKey>(&self, ch: Other) -> bool {
        let key = ch.to_key();
        if let Some(bytes) = &self.bytes {
            if let Ok(idx) = u8::try_from(key) {
                bytes[idx as usize]
            } else {
                false
            }
        } else {
            // For wider `CharT`, compare each stored entry's `to_key()` to
            // the probe key. This mirrors the C++ behavior where the
            // `unordered_set::find` casts the probe to the typed key.
            self.set
                .as_ref()
                .map(|set| set.iter().any(|v| v.to_key() == key))
                .unwrap_or(false)
        }
    }
}
