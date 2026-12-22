//! A bounded set of shape-pinned sessions — the structural answer to MNN's
//! arena growth.
//!
//! MNN grows a session's scratch arena to the largest input shape it has ever
//! been resized to, and never gives it back. Driving one session through a
//! stream of arbitrary shapes therefore ratchets RSS upward for the life of the
//! process, which is exactly what the previous `ocr-rs`-based engine did (and
//! what `gr-ocr`'s width bucketing was written to blunt).
//!
//! A pool inverts that: callers quantise their input to a small fixed set of
//! shapes, and the pool holds at most `capacity` sessions for them. Steady-state
//! memory is then a property of the capacity and the bucket table, not of the
//! input stream. A sealed pool is the strictest form — a shape outside the set
//! is a hard error rather than a silent reshape. An open pool at capacity
//! re-pins its least-recently-used session instead of adding another, which
//! bounds the arena at the largest shape held rather than their sum.

use crate::error::{MnnError, MnnResult};
use crate::model::Model;
use crate::session::Session;
use crate::shape::Shape;

/// How many sessions an open pool will build before it starts re-pinning the
/// least-recently-used one instead of adding another.
///
/// This is a backstop against unbounded arena growth, not a tuning knob. Every
/// session carries its own MNN arena — measured at 24-38 MB per recognition
/// bucket and 24-62 MB per detection geometry — and nothing ever gives one back
/// except by dropping the session, so a caller that quantises badly (or a
/// live-tuning UI sweeping `limit_side_len`, or a live ROI drag) would
/// otherwise ratchet RSS until the process dies.
///
/// Callers that quantise to a bounded shape set should pass a capacity of 1 via
/// [`SessionPool::with_capacity`] and let resizing carry the shape changes; see
/// [`SessionPool::get_mut`] for why that is both smaller and faster than
/// holding one pinned session per shape.
pub const MAX_POOLED_SHAPES: usize = 32;

/// A bounded shape → [`Session`] map.
pub struct SessionPool {
    /// `None` once [`SessionPool::seal`] has run — no further shapes can be
    /// added, and MNN's copy of the model buffer has been freed.
    model: Option<Model>,
    /// Linear-scanned on purpose: bucket tables are a handful of entries, so a
    /// scan of `Copy` shapes beats hashing on the hot path.
    entries: Vec<(Shape, Session)>,
    capacity: usize,
}

impl SessionPool {
    /// Creates an empty pool that will build sessions on demand, up to
    /// [`MAX_POOLED_SHAPES`].
    #[must_use]
    pub fn new(model: Model) -> Self {
        Self::with_capacity(model, MAX_POOLED_SHAPES)
    }

    /// Creates an empty pool that will hold at most `capacity` sessions.
    ///
    /// A capacity of 0 is treated as 1 — a pool that can serve nothing is never
    /// what a caller means.
    #[must_use]
    pub fn with_capacity(model: Model, capacity: usize) -> Self {
        Self {
            model: Some(model),
            entries: Vec::new(),
            capacity: capacity.max(1),
        }
    }

    /// Creates every session up front, then seals the pool.
    ///
    /// This is the shape a production engine wants: all allocation happens at
    /// load time, and any shape the caller failed to anticipate fails loudly
    /// instead of quietly growing the arena.
    ///
    /// # Errors
    /// Returns [`MnnError::SessionCreateFailed`] or [`MnnError::InvalidShape`]
    /// if any shape cannot be allocated.
    pub fn sealed(model: Model, shapes: &[Shape]) -> MnnResult<Self> {
        let mut pool = Self::with_capacity(model, shapes.len().max(MAX_POOLED_SHAPES));
        pool.warm(shapes)?;
        pool.seal();
        Ok(pool)
    }

    /// Pre-creates sessions for `shapes`. Already-present shapes are skipped.
    ///
    /// # Errors
    /// Returns [`MnnError::ShapeNotPooled`] if the pool is sealed and a shape
    /// is missing, or a creation error from MNN.
    pub fn warm(&mut self, shapes: &[Shape]) -> MnnResult<()> {
        for shape in shapes {
            self.get_mut(*shape)?;
        }
        Ok(())
    }

    /// Returns the session for `shape`, creating it if the pool is still open —
    /// evicting the least-recently-used session first if it is at capacity — or
    /// returning it directly if already pooled.
    ///
    /// # Errors
    /// Returns [`MnnError::ShapeNotPooled`] if the pool is sealed and does not
    /// already hold `shape`, or a creation error from MNN.
    pub fn get_mut(&mut self, shape: Shape) -> MnnResult<&mut Session> {
        if let Some(index) = self.entries.iter().position(|(s, _)| *s == shape) {
            // Move to the back so `entries[0]` stays the least-recently-used.
            if index + 1 != self.entries.len() {
                let entry = self.entries.remove(index);
                self.entries.push(entry);
            }
            return Ok(&mut self.entries.last_mut().expect("just pushed").1);
        }

        let Some(model) = self.model.as_ref() else {
            return Err(MnnError::ShapeNotPooled(format!(
                "{shape}; pool is sealed with {}",
                self.describe_shapes()
            )));
        };

        if self.entries.len() >= self.capacity {
            // At capacity an open pool re-pins its least-recently-used session
            // instead of dropping it and building another. MNN grows a
            // session's arena to the largest shape it has ever held and never
            // shrinks it, so reusing one session over a bounded shape set costs
            // the *largest* shape rather than the sum over all of them — 48.8 MB
            // against 189.9 MB for the six shipped recognition buckets. The
            // resize costs ~0.4 ms, against ~10 ms to build a replacement
            // session and 5-23 ms for the forward pass it precedes.
            let mut entry = self.entries.remove(0);
            tracing::debug!(
                from = %entry.0,
                to = %shape,
                capacity = self.capacity,
                "re-pinning LRU MNN session to a new shape"
            );
            entry.1.resize(shape)?;
            entry.0 = shape;
            self.entries.push(entry);
            return Ok(&mut self.entries.last_mut().expect("entry was just pushed").1);
        }

        let session = model.session(shape)?;
        tracing::debug!(shape = %shape, pooled = self.entries.len() + 1, "MNN session pooled");
        self.entries.push((shape, session));
        Ok(&mut self.entries.last_mut().expect("entry was just pushed").1)
    }

    /// Whether `shape` already has a session, without allocating.
    #[must_use]
    pub fn contains(&self, shape: Shape) -> bool {
        self.entries.iter().any(|(s, _)| *s == shape)
    }

    /// Whether `shape` can be run — already pooled, or still poolable.
    ///
    /// An open pool always accepts an unpooled shape: a full pool evicts its
    /// least-recently-used entry to make room rather than refusing (see
    /// [`SessionPool::get_mut`]), so there is no "full" state to report here.
    #[must_use]
    pub fn accepts(&self, shape: Shape) -> bool {
        self.contains(shape) || !self.is_sealed()
    }

    /// Closes the pool to new shapes.
    ///
    /// Idempotent. Existing sessions keep working — they hold the interpreter
    /// alive themselves, so dropping the [`Model`] here only gives up the
    /// ability to compile new ones.
    ///
    /// This does **not** free MNN's model buffer. `Interpreter::releaseModel()`
    /// would, but the compiled sessions read their weights straight out of that
    /// buffer, so the next inference faults — see the note in `cpp/gr_mnn.h`.
    /// The buffer is single-digit MB; the arenas this pool bounds are hundreds.
    pub fn seal(&mut self) {
        if self.model.take().is_some() {
            tracing::debug!(shapes = self.entries.len(), "MNN session pool sealed");
        }
    }

    /// Whether the pool still accepts new shapes.
    #[must_use]
    pub fn is_sealed(&self) -> bool {
        self.model.is_none()
    }

    /// Number of pooled sessions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the pool holds no sessions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The shapes currently pooled, least-recently-used first.
    #[must_use]
    pub fn shapes(&self) -> Vec<Shape> {
        self.entries.iter().map(|(s, _)| *s).collect()
    }

    /// Summed MNN-reported memory across every pooled session, in MB.
    ///
    /// Sessions sharing a runtime also share static memory, so this
    /// over-counts; treat it as an upper bound for diagnostics, not as RSS.
    #[must_use]
    pub fn memory_mb(&self) -> f32 {
        self.entries.iter().filter_map(|(_, s)| s.memory_mb()).sum()
    }

    fn describe_shapes(&self) -> String {
        if self.entries.is_empty() {
            return "no pooled shapes".to_string();
        }
        let list = self
            .entries
            .iter()
            .map(|(s, _)| s.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("pooled shapes: {list}")
    }
}

impl std::fmt::Debug for SessionPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionPool")
            .field("sealed", &self.is_sealed())
            .field("shapes", &self.shapes())
            .finish_non_exhaustive()
    }
}
