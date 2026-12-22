use arrayvec::ArrayVec;
use gr_core::PixelRect;

const INLINE_ROIS: usize = 4;

/// Keep common batches inline without limiting the number of regions in a preset.
#[derive(Debug)]
pub(crate) enum RoiBatch<'a> {
    Borrowed(&'a [PixelRect]),
    Inline(ArrayVec<PixelRect, INLINE_ROIS>),
    Heap(Vec<PixelRect>),
}

impl RoiBatch<'_> {
    pub(crate) fn map<T>(items: &[T], project: impl FnMut(&T) -> PixelRect) -> Self {
        let rects = items.iter().map(project);
        if items.len() <= INLINE_ROIS {
            Self::Inline(rects.collect())
        } else {
            Self::Heap(rects.collect())
        }
    }

    pub(super) fn one(rect: PixelRect) -> Self {
        Self::Inline(std::iter::once(rect).collect())
    }

    pub(crate) fn as_slice(&self) -> &[PixelRect] {
        match self {
            Self::Borrowed(rects) => rects,
            Self::Inline(rects) => rects,
            Self::Heap(rects) => rects,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_and_large_batches_preserve_order_and_multiplicity() {
        for len in [0, 1, INLINE_ROIS, INLINE_ROIS + 1, 200] {
            let input: Vec<_> = (0..len).map(|i| (i % 3) as i32).collect();
            let batch = RoiBatch::map(&input, |&x| PixelRect {
                x,
                y: 1,
                width: 2,
                height: 3,
            });
            assert_eq!(matches!(batch, RoiBatch::Inline(_)), len <= INLINE_ROIS);
            assert!(batch.as_slice().iter().map(|rect| rect.x).eq(input));
        }
    }
}
