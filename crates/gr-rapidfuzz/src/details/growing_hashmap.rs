//! `GrowingHashmap` — open-addressed hash map that can only grow (never
//! shrinks individual entries). Mirrors the C++ `GrowingHashmap<Key, Entry>`
//! used by the Damerau-Levenshtein transposition table. The
//! `HybridGrowingHashmap` variant extends the entry with an ASCII fast path
//! (the C++ uses the same trick to avoid hashing on the common path).
//!
//! Slots are stored as `Option<(K, V)>` — `None` marks an empty bucket. This
//! removes the C++ "value-equals-default" sentinel so any `V` is supported.

use std::hash::{Hash, Hasher};

#[derive(Clone, Debug)]
pub struct GrowingHashmap<K, V> {
    used: usize,
    fill: usize,
    mask: u64,
    map: Vec<Option<(K, V)>>,
}

impl<K, V> GrowingHashmap<K, V> {
    pub fn new() -> Self {
        Self {
            used: 0,
            fill: 0,
            mask: 0,
            map: Vec::new(),
        }
    }

    #[inline]
    pub fn size(&self) -> usize {
        self.used
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        (self.mask as usize) + 1
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.used == 0
    }
}

impl<K: Copy + Eq + Hash, V: Copy> GrowingHashmap<K, V> {
    pub fn get(&self, key: K) -> Option<V> {
        if self.map.is_empty() {
            return None;
        }
        let i = self.lookup(key);
        self.map[i].map(|(_, v)| v)
    }

    /// Returns a mutable reference to the slot for `key`. Allocates and
    /// grows the underlying storage as needed.
    pub fn get_mut(&mut self, key: K) -> &mut V
    where
        V: Default,
    {
        if self.map.is_empty() {
            self.allocate();
        }
        let i = self.lookup(key);
        if self.map[i].is_none() {
            // 2/3 full check.
            self.fill += 1;
            if self.fill * 3 >= ((self.mask as usize) + 1) * 2 {
                self.grow((self.used + 1) * 2);
                // `used` must count the entry being inserted here too — a
                // prior version incremented `used` only on the non-growing
                // path below, silently undercounting `size()` by one for
                // every insertion that happened to trigger a `grow()`.
                self.used += 1;
                let j = self.lookup(key);
                self.map[j] = Some((key, V::default()));
                return &mut self.map[j].as_mut().unwrap().1;
            }
            self.used += 1;
            self.map[i] = Some((key, V::default()));
        }
        &mut self.map[i].as_mut().unwrap().1
    }

    fn allocate(&mut self) {
        const MIN_SIZE: usize = 8;
        self.mask = (MIN_SIZE - 1) as u64;
        self.map = vec![None; MIN_SIZE];
    }

    fn lookup(&self, key: K) -> usize {
        let hash = hash_key(&key) as usize;
        let mask = self.mask as usize;
        let mut i = hash & mask;
        if let Some((k, _)) = &self.map[i] {
            if *k == key {
                return i;
            }
        } else {
            return i;
        }
        let mut perturb = hash as u64;
        loop {
            i = ((i as u64 * 5 + perturb + 1) as usize) & mask;
            match &self.map[i] {
                None => return i,
                Some((k, _)) if *k == key => return i,
                _ => {}
            }
            perturb >>= 5;
        }
    }

    fn grow(&mut self, min_used: usize) {
        let mut new_size = (self.mask as usize) + 1;
        while new_size <= min_used {
            new_size <<= 1;
        }
        let old_map = std::mem::replace(&mut self.map, vec![None; new_size]);
        self.mask = (new_size - 1) as u64;
        self.fill = self.used;
        for slot in old_map.into_iter().flatten() {
            let (k, v) = slot;
            let j = self.lookup(k);
            self.map[j] = Some((k, v));
        }
    }
}

impl<K, V> Default for GrowingHashmap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

/// `HybridGrowingHashmap<K, V>` — a `GrowingHashmap` plus a fixed-size
/// `[V; 256]` fast path for ASCII keys. Mirrors the C++ `HybridGrowingHashmap`.
#[derive(Clone, Debug)]
pub struct HybridGrowingHashmap<K, V> {
    map: GrowingHashmap<K, V>,
    extended_ascii: [Option<V>; 256],
}

impl<K, V> Default for HybridGrowingHashmap<K, V>
where
    V: Copy + Default,
{
    fn default() -> Self {
        Self {
            map: GrowingHashmap::new(),
            extended_ascii: [None; 256],
        }
    }
}

impl<K, V> HybridGrowingHashmap<K, V>
where
    K: Copy + Eq + Hash + Default + IntoKey<K>,
    V: Copy + Default,
{
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_ascii(&self, key: u8) -> Option<V> {
        self.extended_ascii[key as usize]
    }

    pub fn get<Probe: IntoKey<K>>(&self, key: Probe) -> Option<V> {
        if let Some(ascii) = key.as_ascii() {
            self.extended_ascii[ascii as usize]
        } else {
            self.map.get(key.into_key())
        }
    }

    pub fn get_mut_ascii(&mut self, key: u8) -> &mut V {
        self.extended_ascii[key as usize].get_or_insert_with(V::default)
    }

    pub fn get_mut<Probe: IntoKey<K>>(&mut self, key: Probe) -> &mut V
    where
        V: Default,
    {
        if let Some(ascii) = key.as_ascii() {
            self.extended_ascii[ascii as usize].get_or_insert_with(V::default)
        } else {
            self.map.get_mut(key.into_key())
        }
    }
}

/// Trait mapping a probe key into either the ASCII fast-path or the typed
/// `GrowingHashmap` key.
pub trait IntoKey<K> {
    fn as_ascii(&self) -> Option<u8>;
    fn into_key(self) -> K;
}

impl IntoKey<u32> for u32 {
    fn as_ascii(&self) -> Option<u8> {
        u8::try_from(*self).ok()
    }
    fn into_key(self) -> u32 {
        self
    }
}

impl IntoKey<char> for char {
    fn as_ascii(&self) -> Option<u8> {
        let v = *self as u32;
        u8::try_from(v).ok()
    }
    fn into_key(self) -> char {
        self
    }
}

impl IntoKey<u8> for u8 {
    fn as_ascii(&self) -> Option<u8> {
        Some(*self)
    }
    fn into_key(self) -> u8 {
        self
    }
}

/// Hashing helper — `DefaultHasher` (SipHash 1-3) is more than enough for the
/// workloads this hashmap sees (small alphabets, a handful of keys per
/// algorithm call). Keeping it here avoids a dependency on `ahash` or
/// `rustc-hash`.
fn hash_key<K: Hash>(k: &K) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    let mut h = DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}
