//! Tensor shapes and borrowed output views.
//!
//! Deliberately defined here rather than re-exported from `gr-ocr-mnn`: the
//! pipeline must compile and be testable with the `mnn` feature off.

use crate::error::{EngineError, EngineResult};

/// Largest rank the pipeline ever deals with — MNN's own limit is 6, and the
/// PP-OCR graphs use 3 (`[N, T, C]`) or 4 (`[N, C, H, W]`).
pub const MAX_RANK: usize = 6;

/// A tensor shape of up to [`MAX_RANK`] dimensions. `Copy`, so it can be a
/// bucket-table key without allocating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shape {
    dims: [i32; MAX_RANK],
    rank: u8,
}

impl Shape {
    /// Builds a 4-D NCHW shape.
    ///
    /// # Errors
    /// Returns [`EngineError::UnsupportedShape`] if any extent is not positive.
    pub fn nchw(n: usize, c: usize, h: usize, w: usize) -> EngineResult<Self> {
        Self::new(&[n as i32, c as i32, h as i32, w as i32])
    }

    /// Builds a shape from an arbitrary extent list.
    ///
    /// # Errors
    /// Returns [`EngineError::UnsupportedShape`] if the list is empty, longer
    /// than [`MAX_RANK`], or contains a non-positive extent.
    pub fn new(dims: &[i32]) -> EngineResult<Self> {
        if dims.is_empty() || dims.len() > MAX_RANK {
            return Err(EngineError::UnsupportedShape(format!(
                "rank {}, expected 1..={MAX_RANK}",
                dims.len()
            )));
        }
        if let Some(bad) = dims.iter().position(|d| *d <= 0) {
            return Err(EngineError::UnsupportedShape(format!(
                "dimension {bad} is {}, expected > 0",
                dims[bad]
            )));
        }
        let mut buf = [0_i32; MAX_RANK];
        buf[..dims.len()].copy_from_slice(dims);
        Ok(Self {
            dims: buf,
            rank: dims.len() as u8,
        })
    }

    /// The extents, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[i32] {
        &self.dims[..self.rank as usize]
    }

    /// Number of dimensions.
    #[must_use]
    pub fn rank(&self) -> usize {
        self.rank as usize
    }

    /// Extent of dimension `index`, or `None` when out of range.
    #[must_use]
    pub fn dim(&self, index: usize) -> Option<usize> {
        self.as_slice().get(index).map(|d| *d as usize)
    }

    /// Total element count.
    #[must_use]
    pub fn elements(&self) -> usize {
        self.as_slice().iter().map(|d| *d as usize).product()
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

/// A borrowed look at a backend's output buffer.
#[derive(Debug, Clone, Copy)]
pub struct TensorView<'a> {
    data: &'a [f32],
    shape: Shape,
}

impl<'a> TensorView<'a> {
    /// Wraps `data` as a tensor of `shape`.
    ///
    /// # Errors
    /// Returns [`EngineError::OutputShape`] if `data` is not exactly
    /// `shape.elements()` long.
    pub fn new(data: &'a [f32], shape: Shape) -> EngineResult<Self> {
        if data.len() != shape.elements() {
            return Err(EngineError::OutputShape(format!(
                "{} values for shape {shape} ({} expected)",
                data.len(),
                shape.elements()
            )));
        }
        Ok(Self { data, shape })
    }

    /// The raw values, in row-major order.
    #[must_use]
    pub fn data(&self) -> &'a [f32] {
        self.data
    }

    /// The tensor's shape.
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nchw_shape_reports_extents_and_element_count() {
        let s = Shape::nchw(2, 3, 48, 320).expect("valid shape");
        assert_eq!(s.rank(), 4);
        assert_eq!(s.dim(0), Some(2));
        assert_eq!(s.dim(3), Some(320));
        assert_eq!(s.dim(9), None);
        assert_eq!(s.elements(), 2 * 3 * 48 * 320);
        assert_eq!(s.to_string(), "[2x3x48x320]");
    }

    #[test]
    fn shape_rejects_empty_oversized_and_non_positive() {
        assert!(Shape::new(&[]).is_err());
        assert!(Shape::new(&[1, 1, 1, 1, 1, 1, 1]).is_err());
        assert!(Shape::nchw(1, 3, 0, 32).is_err());
    }

    #[test]
    fn tensor_view_checks_length_against_shape() {
        let shape = Shape::new(&[1, 2, 3]).expect("valid shape");
        let good = vec![0.0_f32; 6];
        assert!(TensorView::new(&good, shape).is_ok());

        let bad = vec![0.0_f32; 5];
        assert!(matches!(
            TensorView::new(&bad, shape),
            Err(EngineError::OutputShape(_))
        ));
    }
}
