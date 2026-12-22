//! Monotonic timing metadata for one inference tick that actually recognized
//! text.
//!
//! A pending candidate can be recognized on several ticks, emitted on a later
//! `Unchanged` tick, and — for a short tracked line — confirmed one capture
//! after it first appeared. The stage costs, the first-recognition capture
//! anchor and the stabilization wait must all describe **one** occurrence,
//! otherwise `e2e_ms` can be smaller than the fields it is compared against.
//! [`RecognitionTiming`] is the packet that travels with a candidate so the
//! inference task and the tracked-line state can keep that invariant:
//!
//! - `captured_at` is the capture of the frame that first recognized the
//!   occurrence (the left edge of the session's `e2e_ms`);
//! - `recognized_at` is the monotonic instant recognition of that same tick
//!   completed (the left edge of `debounce_ms`);
//! - the four `*_ms` values are that tick's OCR stage costs.
//!
//! Because `recognized_at` is stamped after the stages have run,
//! `debounce_ms = emission − recognized_at` is disjoint from the reported
//! stage costs. The session can therefore assert
//! `e2e_ms >= debounce_ms + stage costs` without subtracting an overlapping
//! interval.

use std::time::Instant;

/// Timing metadata for one tick that ran OCR recognition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecognitionTiming {
    /// Monotonic capture instant of the frame this tick recognized.
    pub captured_at: Instant,
    /// Monotonic instant this tick's recognition completed. Always at or after
    /// `captured_at`; the reported stage costs sit inside that span.
    pub recognized_at: Instant,
    /// Capture stage duration in milliseconds.
    pub capture_ms: f64,
    /// Preprocessing stage duration in milliseconds.
    pub preprocess_ms: f64,
    /// Detection (signal gate + model) stage duration in milliseconds.
    pub detect_ms: f64,
    /// Recognition stage duration in milliseconds.
    pub recognize_ms: f64,
}

impl RecognitionTiming {
    /// Timing for a caller that did not measure OCR stages (the synchronous
    /// dev preview and tests without a real inference tick).
    ///
    /// The capture anchor is preserved; recognition is treated as completing
    /// immediately and every stage cost is zero.
    #[must_use]
    pub fn unmeasured(captured_at: Instant) -> Self {
        Self {
            captured_at,
            recognized_at: captured_at,
            capture_ms: 0.0,
            preprocess_ms: 0.0,
            detect_ms: 0.0,
            recognize_ms: 0.0,
        }
    }
}
