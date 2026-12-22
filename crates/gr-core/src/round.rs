//! Shared numeric rounding for human-readable logs.

/// Round to two decimal places (e.g. `15.7643` → `15.76`, `0.8534` → `0.85`).
///
/// Used to keep millisecond timings and confidence values in log output
/// readable instead of printing long binary-float tails. Centralized here so
/// every log site rounds the same way.
#[must_use]
pub fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_to_two_places() {
        assert_eq!(round2(15.7643), 15.76);
        assert_eq!(round2(15.765), 15.77);
        assert_eq!(round2(0.8534), 0.85);
    }

    #[test]
    fn leaves_short_values_untouched() {
        assert_eq!(round2(15.7), 15.7);
        assert_eq!(round2(3.0), 3.0);
        assert_eq!(round2(0.0), 0.0);
    }
}
