//! Tensor shapes. Fixed-capacity and `Copy`, so a shape can be a map key or a
//! pool lookup without allocating.

use crate::error::{MnnError, MnnResult};

/// MNN's own limit — `Interpreter::resizeTensor` documents "at most 6 dims".
pub const MAX_DIMS: usize = 6;

/// A tensor shape of up to [`MAX_DIMS`] dimensions.
///
/// Inputs are always NCHW; outputs may be 3-D (`[N, T, C]` for a CTC
/// recognizer) or 4-D (`[N, 1, H, W]` for a DB probability map).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shape {
    dims: [i32; MAX_DIMS],
    len: u8,
}

impl Shape {
    /// Builds a 4-D NCHW shape.
    ///
    /// # Errors
    /// Returns [`MnnError::InvalidShape`] if any extent is not positive.
    pub fn nchw(n: i32, c: i32, h: i32, w: i32) -> MnnResult<Self> {
        Self::from_slice(&[n, c, h, w])
    }

    /// Builds a shape from an arbitrary extent list.
    ///
    /// # Errors
    /// Returns [`MnnError::InvalidShape`] if the list is empty, longer than
    /// [`MAX_DIMS`], or contains a non-positive extent.
    pub fn from_slice(dims: &[i32]) -> MnnResult<Self> {
        if dims.is_empty() || dims.len() > MAX_DIMS {
            return Err(MnnError::InvalidShape(format!(
                "{} dimensions, expected 1..={MAX_DIMS}",
                dims.len()
            )));
        }
        if let Some(bad) = dims.iter().position(|d| *d <= 0) {
            return Err(MnnError::InvalidShape(format!(
                "dimension {bad} is {}, expected > 0",
                dims[bad]
            )));
        }
        let mut buf = [0_i32; MAX_DIMS];
        buf[..dims.len()].copy_from_slice(dims);
        Ok(Self {
            dims: buf,
            len: dims.len() as u8,
        })
    }

    /// The extents, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[i32] {
        &self.dims[..self.len as usize]
    }

    /// Number of dimensions.
    #[must_use]
    pub fn rank(&self) -> usize {
        self.len as usize
    }

    /// Extent of dimension `index`, or `None` when out of range.
    #[must_use]
    pub fn dim(&self, index: usize) -> Option<i32> {
        self.as_slice().get(index).copied()
    }

    /// Total element count.
    #[must_use]
    pub fn elements(&self) -> usize {
        self.as_slice()
            .iter()
            .map(|d| *d as usize)
            .product::<usize>()
    }
}

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[")?;
        for (i, d) in self.as_slice().iter().enumerate() {
            if i > 0 {
                write!(f, "x")?;
            }
            write!(f, "{d}")?;
        }
        write!(f, "]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nchw_reports_rank_and_element_count() {
        let s = Shape::nchw(1, 3, 48, 320).expect("valid shape");
        assert_eq!(s.rank(), 4);
        assert_eq!(s.as_slice(), &[1, 3, 48, 320]);
        assert_eq!(s.elements(), 3 * 48 * 320);
        assert_eq!(s.dim(3), Some(320));
        assert_eq!(s.dim(4), None);
    }

    #[test]
    fn rejects_non_positive_and_oversized_shapes() {
        assert!(matches!(
            Shape::nchw(1, 3, 0, 320),
            Err(MnnError::InvalidShape(_))
        ));
        assert!(matches!(
            Shape::from_slice(&[]),
            Err(MnnError::InvalidShape(_))
        ));
        assert!(matches!(
            Shape::from_slice(&[1, 1, 1, 1, 1, 1, 1]),
            Err(MnnError::InvalidShape(_))
        ));
    }

    #[test]
    fn display_is_readable() {
        let s = Shape::nchw(2, 3, 48, 160).expect("valid shape");
        assert_eq!(s.to_string(), "[2x3x48x160]");
    }
}
