//! Packing detected crops into bucketed recognition batches.
//!
//! Every crop is scaled to the model's fixed height, its width rounded up to the
//! nearest bucket, and crops sharing a bucket are batched together. Two things
//! fall out of that:
//!
//! - The backend only ever sees shapes from `width_buckets x batch_buckets`, so
//!   the session pool is bounded no matter what the detector produces. This is
//!   the property that keeps MNN's arena flat.
//! - Crops are sorted by aspect ratio before batching, so a batch is padded to
//!   roughly its own width instead of to the widest line on screen — the same
//!   reason PaddleOCR sorts before `resize_norm_img_batch`.
//!
//! Padding is zeros *after* normalization, matching PaddleOCR's
//! `resize_norm_img` (`padding_im = np.zeros(...)`), because that is what the
//! recognizer was trained to ignore.

use fast_image_resize::images::Image as FirImage;
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, GenericImageView};

use crate::error::{EngineError, EngineResult};
use crate::manifest::RecSpec;
use crate::normalize::{channels_of, source_pixel_type, Normalizer};
use crate::tensor::Shape;

/// One backend call: which crops go in it, and at what shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecBatch {
    /// Indices into the caller's crop slice, in the order they occupy the batch.
    pub items: Vec<usize>,
    /// Padded input width for this batch.
    pub width: u32,
    /// Batch extent, always a value from `RecSpec::batch_buckets`. May exceed
    /// `items.len()`, in which case the tail rows are zero-filled.
    pub batch: u32,
}

impl RecBatch {
    /// The tensor shape this batch runs at.
    ///
    /// # Errors
    /// Returns [`EngineError::UnsupportedShape`] if any extent is not positive.
    pub fn shape(&self, height: u32) -> EngineResult<Shape> {
        Shape::nchw(self.batch as usize, 3, height as usize, self.width as usize)
    }
}

/// Rounds `value` up to the smallest bucket that fits, or the largest bucket
/// when nothing does.
fn bucket_for(value: u32, buckets: &[u32]) -> u32 {
    buckets
        .iter()
        .copied()
        .find(|b| *b >= value)
        .unwrap_or_else(|| buckets.last().copied().unwrap_or(value))
}

/// The unpadded width a crop wants at the model's fixed height.
fn scaled_width(crop_w: u32, crop_h: u32, height: u32) -> u32 {
    if crop_h == 0 {
        return 1;
    }
    ((crop_w as f32 * height as f32) / crop_h as f32)
        .round()
        .max(1.0) as u32
}

/// Groups crops into bucketed batches.
///
/// # Errors
/// Returns [`EngineError::Manifest`] if the bucket tables are empty.
pub fn plan(crops: &[&DynamicImage], spec: &RecSpec) -> EngineResult<Vec<RecBatch>> {
    if spec.width_buckets.is_empty() || spec.batch_buckets.is_empty() {
        return Err(EngineError::Manifest(
            "recognition bucket tables must not be empty".into(),
        ));
    }
    if crops.is_empty() {
        return Ok(Vec::new());
    }

    // Bucket each crop, then group. Sorting by bucket keeps similar-width lines
    // together so padding waste stays local to a batch.
    let mut tagged: Vec<(u32, usize)> = crops
        .iter()
        .enumerate()
        .map(|(i, crop)| {
            let (w, h) = crop.dimensions();
            let want = scaled_width(w, h, spec.height);
            (bucket_for(want, &spec.width_buckets), i)
        })
        .collect();
    tagged.sort_by_key(|(bucket, index)| (*bucket, *index));

    let max_batch = spec
        .batch_buckets
        .last()
        .copied()
        .expect("batch_buckets is non-empty");
    if max_batch == 0 {
        return Err(EngineError::Manifest(
            "recognition batch bucket table must not contain 0".into(),
        ));
    }

    let mut batches = Vec::new();
    let mut cursor = 0;
    while cursor < tagged.len() {
        let width = tagged[cursor].0;
        let end = tagged[cursor..]
            .iter()
            .position(|(b, _)| *b != width)
            .map_or(tagged.len(), |offset| cursor + offset);

        for chunk in tagged[cursor..end].chunks(max_batch as usize) {
            let items: Vec<usize> = chunk.iter().map(|(_, i)| *i).collect();
            let batch = bucket_for(items.len() as u32, &spec.batch_buckets);
            batches.push(RecBatch {
                items,
                width,
                batch,
            });
        }
        cursor = end;
    }
    Ok(batches)
}

/// Reusable scratch for recognition preprocessing.
#[derive(Debug)]
pub struct RecPreprocess {
    resizer: Resizer,
    /// Backing store for the resize target, grown but never shrunk.
    ///
    /// A plain cached `Image` keyed on its exact size would miss on almost
    /// every crop: each line scales to its *own* unpadded width, not the
    /// bucket's, so two lines on screen thrash a size-keyed cache once per
    /// frame forever. Keeping the bytes and re-viewing them at whatever size
    /// the current crop needs makes the steady state genuinely allocation-free.
    dst: Vec<u8>,
    norm: Normalizer,
}

impl Default for RecPreprocess {
    fn default() -> Self {
        Self::new()
    }
}

impl RecPreprocess {
    /// Creates the scratch. Allocates nothing until the first `fill`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            resizer: Resizer::new(),
            dst: Vec::new(),
            norm: Normalizer::new(),
        }
    }

    /// Writes `batch` into `out` as a normalized NCHW tensor.
    ///
    /// `out` must be `batch.batch * 3 * height * batch.width` floats.
    ///
    /// # Errors
    /// Returns [`EngineError::UnsupportedShape`] if `out` is the wrong length,
    /// or [`EngineError::Image`] if a crop cannot be resized.
    pub fn fill(
        &mut self,
        crops: &[&DynamicImage],
        batch: &RecBatch,
        spec: &RecSpec,
        out: &mut [f32],
    ) -> EngineResult<()> {
        let h = spec.height as usize;
        let w = batch.width as usize;
        let plane = h * w;
        let per_item = 3 * plane;
        let expected = batch.batch as usize * per_item;
        if out.len() != expected {
            return Err(EngineError::UnsupportedShape(format!(
                "recognition buffer is {} floats, expected {expected}",
                out.len()
            )));
        }

        // Zero first: this both pads each crop to the bucket width and blanks
        // the unused tail rows of an under-full batch.
        out.fill(0.0);

        for (slot, crop_index) in batch.items.iter().enumerate() {
            let crop = crops.get(*crop_index).ok_or_else(|| {
                EngineError::Image(format!("batch references crop {crop_index} out of range"))
            })?;
            let (cw, ch) = crop.dimensions();
            let target_w = scaled_width(cw, ch, spec.height).min(batch.width) as usize;

            let pixel_type = source_pixel_type(crop)?;
            let channels = channels_of(pixel_type);
            let bytes = target_w * h * channels;
            if self.dst.len() < bytes {
                self.dst.resize(bytes, 0);
            }
            let mut dst = FirImage::from_slice_u8(
                target_w as u32,
                spec.height,
                &mut self.dst[..bytes],
                pixel_type,
            )
            .map_err(|e| EngineError::Image(format!("recognition resize target: {e}")))?;

            // Bilinear over Lanczos3: on a 48-pixel-tall text line the sharper
            // filter costs several times more for no measurable CER change.
            let options =
                ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
            self.resizer
                .resize(*crop, &mut dst, &options)
                .map_err(|e| EngineError::Image(format!("recognition resize failed: {e}")))?;

            self.norm.write_planes(
                dst.buffer(),
                channels,
                target_w,
                h,
                spec.channel_order,
                spec.scale,
                spec.mean,
                spec.std,
                &mut out[slot * per_item..],
                w,
                plane,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GrayImage;

    /// The batching rules are what these tests describe, so the bucket tables
    /// are pinned here rather than inherited from the tuned production
    /// defaults (which ship a single batch bucket).
    fn spec() -> RecSpec {
        RecSpec {
            width_buckets: vec![160, 240, 320, 480, 640, 960],
            batch_buckets: vec![1, 2, 4, 8],
            ..RecSpec::default()
        }
    }

    fn gray(w: u32, h: u32, value: u8) -> DynamicImage {
        DynamicImage::ImageLuma8(GrayImage::from_pixel(w, h, image::Luma([value])))
    }

    #[test]
    fn width_is_bucketed_up_never_down() {
        let buckets = vec![160, 320, 640];
        assert_eq!(bucket_for(1, &buckets), 160);
        assert_eq!(bucket_for(160, &buckets), 160);
        assert_eq!(bucket_for(161, &buckets), 320);
        // Wider than everything: squeezed into the largest bucket.
        assert_eq!(bucket_for(5000, &buckets), 640);
    }

    #[test]
    fn scaled_width_preserves_aspect_at_the_model_height() {
        // 200x50 at height 48 -> 192.
        assert_eq!(scaled_width(200, 50, 48), 192);
        assert_eq!(scaled_width(0, 50, 48), 1);
        assert_eq!(scaled_width(100, 0, 48), 1);
    }

    #[test]
    fn crops_of_similar_width_share_a_batch() {
        let a = gray(200, 50, 0);
        let b = gray(210, 50, 0);
        let crops = vec![&a, &b];
        let batches = plan(&crops, &spec()).expect("plans");
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].items.len(), 2);
        assert_eq!(batches[0].batch, 2);
    }

    #[test]
    fn crops_in_different_width_buckets_do_not_share_a_batch() {
        let narrow = gray(100, 50, 0); // -> 96 -> bucket 160
        let wide = gray(1000, 50, 0); // -> 960 -> bucket 960
        let crops = vec![&narrow, &wide];
        let batches = plan(&crops, &spec()).expect("plans");
        assert_eq!(batches.len(), 2);
        let widths: Vec<u32> = batches.iter().map(|b| b.width).collect();
        assert_eq!(widths, vec![160, 960]);
    }

    #[test]
    fn batch_extent_rounds_up_to_a_bucket() {
        let a = gray(200, 50, 0);
        let crops = vec![&a, &a, &a];
        let batches = plan(&crops, &spec()).expect("plans");
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].items.len(), 3);
        assert_eq!(
            batches[0].batch, 4,
            "3 crops should round up to the 4 bucket"
        );
    }

    #[test]
    fn oversized_groups_split_at_the_largest_batch_bucket() {
        let a = gray(200, 50, 0);
        let crops: Vec<&DynamicImage> = (0..10).map(|_| &a).collect();
        let batches = plan(&crops, &spec()).expect("plans");
        // 10 crops, max batch bucket 8 -> 8 + 2.
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].items.len(), 8);
        assert_eq!(batches[1].items.len(), 2);
    }

    #[test]
    fn every_planned_shape_comes_from_the_bucket_tables() {
        let s = spec();
        let sizes = [(80, 50), (300, 48), (700, 40), (2000, 60)];
        let images: Vec<DynamicImage> = sizes.iter().map(|(w, h)| gray(*w, *h, 0)).collect();
        let crops: Vec<&DynamicImage> = images.iter().collect();
        for batch in plan(&crops, &s).expect("plans") {
            assert!(s.width_buckets.contains(&batch.width), "{}", batch.width);
            assert!(s.batch_buckets.contains(&batch.batch), "{}", batch.batch);
        }
    }

    #[test]
    fn planning_no_crops_yields_no_batches() {
        assert!(plan(&[], &spec()).expect("plans").is_empty());
    }

    #[test]
    fn a_zero_batch_bucket_is_rejected_rather_than_panicking() {
        // `chunks(0)` panics; a bucket table containing 0 is reachable through
        // `Recognizer::set_spec` or a hand-built manifest that skips
        // `ModelManifest::validate`, so this must be a plan()-time error.
        let s = RecSpec {
            batch_buckets: vec![0],
            ..spec()
        };
        let a = gray(200, 50, 0);
        assert!(matches!(plan(&[&a], &s), Err(EngineError::Manifest(_))));
    }

    #[test]
    fn fill_pads_the_unused_width_with_zeros() {
        let s = spec();
        // 100x50 -> 96 wide at height 48, padded into the 160 bucket.
        let img = gray(100, 50, 255);
        let crops = vec![&img];
        let batches = plan(&crops, &s).expect("plans");
        let batch = &batches[0];
        assert_eq!(batch.width, 160);

        let shape = batch.shape(s.height).expect("valid shape");
        let mut out = vec![7.0_f32; shape.elements()];
        RecPreprocess::new()
            .fill(&crops, batch, &s, &mut out)
            .expect("fills");

        let w = batch.width as usize;
        // Inside the content region: 255 normalized by (x/255 - 0.5)/0.5 = 1.0.
        assert!((out[0] - 1.0).abs() < 1e-5, "content {}", out[0]);
        // Past the crop's own width: zero padding, not the 7.0 we pre-filled.
        assert_eq!(out[w - 1], 0.0, "padding should be zeroed");
    }

    #[test]
    fn fill_blanks_the_unused_rows_of_an_under_full_batch() {
        let s = spec();
        let img = gray(200, 50, 255);
        let crops = vec![&img, &img, &img];
        let batches = plan(&crops, &s).expect("plans");
        let batch = &batches[0];
        assert_eq!(batch.batch, 4);

        let shape = batch.shape(s.height).expect("valid shape");
        let mut out = vec![7.0_f32; shape.elements()];
        RecPreprocess::new()
            .fill(&crops, batch, &s, &mut out)
            .expect("fills");

        let per_item = 3 * s.height as usize * batch.width as usize;
        assert_eq!(out[3 * per_item], 0.0, "the 4th slot has no crop");
    }

    #[test]
    fn the_resize_scratch_is_not_reallocated_once_it_has_seen_the_widest_crop() {
        let s = spec();
        // Two lines of different widths — the case a size-keyed cache misses on
        // twice per frame, forever, because each crop scales to its own
        // unpadded width rather than to its bucket.
        let wide = gray(600, 50, 255);
        let narrow = gray(200, 50, 255);
        let crops = vec![&wide, &narrow];
        let batches = plan(&crops, &s).expect("plans");
        assert_eq!(batches.len(), 2, "different buckets, so two batches");

        let mut pre = RecPreprocess::new();
        let run = |pre: &mut RecPreprocess| {
            for batch in &batches {
                let shape = batch.shape(s.height).expect("valid shape");
                let mut out = vec![0.0_f32; shape.elements()];
                pre.fill(&crops, batch, &s, &mut out).expect("fills");
            }
        };

        run(&mut pre);
        let warm = (pre.dst.as_ptr(), pre.dst.len());
        for _ in 0..3 {
            run(&mut pre);
        }
        assert_eq!(
            (pre.dst.as_ptr(), pre.dst.len()),
            warm,
            "steady state must not touch the allocator"
        );
    }

    #[test]
    fn a_wrongly_sized_buffer_is_rejected() {
        let s = spec();
        let img = gray(200, 50, 0);
        let crops = vec![&img];
        let batch = &plan(&crops, &s).expect("plans")[0];
        let mut out = vec![0.0_f32; 4];
        assert!(matches!(
            RecPreprocess::new().fill(&crops, batch, &s, &mut out),
            Err(EngineError::UnsupportedShape(_))
        ));
    }
}
