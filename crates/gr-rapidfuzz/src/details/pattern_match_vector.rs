//! `PatternMatchVector` and `BlockPatternMatchVector` — 64-bit bitmask used by
//! the Hyyrö/Myers bit-parallel algorithms (Levenshtein, LCSseq, OSA).
//!
//! The C++ code stores the pattern's bitmask as `std::array<u64, 256>` for the
//! ASCII range plus a small hashmap for any wider code point. The Rust port
//! mirrors that layout exactly. Characters are converted to `u64` keys via
//! `to_key` so callers can pass either `u8` (ASCII fast path) or `char`
//! (Unicode). For `char` we use `ch as u64` (matching the C++ `(uint64_t)ch`
//! cast, which is the same on every platform).

/// Open-addressed hashmap with the CPython/Ruby-style collision-resolution
/// strategy used by the C++ `BitvectorHashmap`. Backing store is a fixed
/// `[MapElem; 128]`.
#[derive(Clone, Copy)]
struct MapElem {
    key: u64,
    value: u64,
}

const EMPTY_ELEM: MapElem = MapElem { key: 0, value: 0 };

fn lookup_in(map: &[MapElem; 128], key: u64) -> usize {
    let mut i = (key % 128) as usize;
    if map[i].value == 0 || map[i].key == key {
        return i;
    }
    let mut perturb = key;
    loop {
        i = ((i as u64 * 5 + perturb + 1) % 128) as usize;
        if map[i].value == 0 || map[i].key == key {
            return i;
        }
        perturb >>= 5;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BitvectorHashmap {
    map: [MapElem; 128],
}

impl Default for BitvectorHashmap {
    fn default() -> Self {
        Self {
            map: [EMPTY_ELEM; 128],
        }
    }
}

impl BitvectorHashmap {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn get(&self, key: u64) -> u64 {
        self.map[lookup_in(&self.map, key)].value
    }

    #[inline]
    pub fn get_or_insert(&mut self, key: u64) -> &mut u64 {
        let i = lookup_in(&self.map, key);
        self.map[i].key = key;
        &mut self.map[i].value
    }
}

/// Single-block PMV for `s1.size() <= 64`.
#[derive(Clone)]
pub struct PatternMatchVector {
    map: BitvectorHashmap,
    extended_ascii: [u64; 256],
}

impl Default for PatternMatchVector {
    fn default() -> Self {
        Self {
            map: BitvectorHashmap::new(),
            extended_ascii: [0u64; 256],
        }
    }
}

impl PatternMatchVector {
    pub fn from_slice<T: ToKey + Copy>(s: &[T]) -> Self {
        let mut v = Self::default();
        v.insert(s);
        v
    }

    /// Number of 64-bit words used to encode the pattern — always 1 for the
    /// single-block variant.
    pub fn size(&self) -> usize {
        1
    }

    pub fn insert<T: ToKey + Copy>(&mut self, s: &[T]) {
        let mut mask: u64 = 1;
        for ch in s {
            let key = ch.to_key();
            self.insert_mask_u64(key, mask);
            mask = mask.rotate_left(1);
        }
    }

    pub fn insert_mask<T: ToKey>(&mut self, key: T, mask: u64) {
        self.insert_mask_u64(key.to_key(), mask);
    }

    #[inline]
    fn insert_mask_u64(&mut self, key_u64: u64, mask: u64) {
        if key_u64 <= 255 {
            self.extended_ascii[key_u64 as usize] |= mask;
        } else {
            *self.map.get_or_insert(key_u64) |= mask;
        }
    }

    #[inline]
    pub fn get<T: ToKey>(&self, _block: usize, key: T) -> u64 {
        let key_u64 = key.to_key();
        if key_u64 <= 255 {
            self.extended_ascii[key_u64 as usize]
        } else {
            self.map.get(key_u64)
        }
    }
}

/// Block-wise PMV for `s1.size() > 64`. Stores one bitmask row per 64 chars
/// of `s1`. ASCII values go in a `Vec<[u64; 256]>` (one row per block); high
/// codepoints are kept in a single lazily-allocated `BitvectorHashmap` keyed
/// by `(block << 32) | codepoint`.
#[derive(Clone)]
pub struct BlockPatternMatchVector {
    block_count: usize,
    map: Option<BitvectorHashmap>,
    extended_ascii: Vec<[u64; 256]>,
}

impl BlockPatternMatchVector {
    pub fn from_slice<T: ToKey + Copy>(s: &[T]) -> Self {
        let block_count = std::cmp::max(1, (s.len() + 63) / 64);
        let mut v = Self {
            block_count,
            map: None,
            extended_ascii: vec![[0u64; 256]; block_count],
        };
        v.insert(s);
        v
    }

    pub fn size(&self) -> usize {
        self.block_count
    }

    pub fn insert<T: ToKey + Copy>(&mut self, s: &[T]) {
        let mut mask: u64 = 1;
        for (i, ch) in s.iter().enumerate() {
            let block = i / 64;
            self.insert_mask(block, *ch, mask);
            mask = mask.rotate_left(1);
        }
    }

    pub fn insert_mask<T: ToKey>(&mut self, block: usize, key: T, mask: u64) {
        debug_assert!(block < self.block_count);
        let key_u64 = key.to_key();
        if key_u64 <= 255 {
            self.extended_ascii[block][key_u64 as usize] |= mask;
        } else {
            if self.map.is_none() {
                self.map = Some(BitvectorHashmap::new());
            }
            let composed = ((block as u64) << 32) | (key_u64 & 0xFFFFFFFF);
            *self.map.as_mut().unwrap().get_or_insert(composed) |= mask;
        }
    }

    #[inline]
    pub fn get<T: ToKey>(&self, block: usize, key: T) -> u64 {
        let key_u64 = key.to_key();
        if key_u64 <= 255 {
            self.extended_ascii[block][key_u64 as usize]
        } else if let Some(map) = &self.map {
            let composed = ((block as u64) << 32) | (key_u64 & 0xFFFFFFFF);
            map.get(composed)
        } else {
            0
        }
    }
}

/// Trait mapping a character-like value to the `u64` key the PMV uses. `u8`
/// and `char` (via `as u64`) are the two cases the C++ PMV supports.
pub trait ToKey {
    fn to_key(self) -> u64;
}

impl ToKey for u8 {
    #[inline]
    fn to_key(self) -> u64 {
        self as u64
    }
}

impl ToKey for char {
    #[inline]
    fn to_key(self) -> u64 {
        self as u64
    }
}

impl ToKey for u32 {
    #[inline]
    fn to_key(self) -> u64 {
        self as u64
    }
}
