//! The engine's tuning, in Rust.
//!
//! Every value a PP-OCR model needs — normalization constants, input geometry,
//! DB thresholds, bucket tables — lives in the `Default` impls below, next to
//! the measurement or the published source that justifies it. Nothing is read
//! from disk: a models directory only has to contain the three files named by
//! [`DET_FILE`], [`REC_FILE`], and [`CHARSET_FILE`].
//!
//! The numbers are PP-OCRv6 small's own published values, taken from the
//! `inference.yml` shipped inside `PaddlePaddle/PP-OCRv6_small_det_onnx` and
//! `..._rec_onnx` — not from RapidOCR or `ocr-rs`, both of which still carry
//! pre-v6 values (thresh 0.3, box_thresh 0.5, unclip 1.5-1.6) and apply them to
//! v6 weights regardless. One default deliberately departs from PaddleOCR,
//! measured on `tweaks/gta3de` and explained at its definition: [`LimitType`].
//!
//! The types still derive serde so the benchmark sweep can round-trip a
//! configuration; that is a debugging convenience, not a config file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{EngineError, EngineResult};

/// Detection weights filename inside a models directory.
pub const DET_FILE: &str = "det.mnn";
/// Recognition weights filename.
pub const REC_FILE: &str = "rec.mnn";
/// Charset filename, one CTC label per line.
pub const CHARSET_FILE: &str = "keys.txt";

/// Channel order the model was trained on. PaddleOCR decodes with OpenCV, so
/// its models expect BGR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChannelOrder {
    /// Blue, green, red — what PaddleOCR trains against.
    #[default]
    Bgr,
    /// Red, green, blue.
    Rgb,
}

/// Which side `limit_side_len` applies to when resizing for detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LimitType {
    /// Cap the **longer** side at `limit_side_len`, downscaling when needed.
    ///
    /// This is the right rule for subtitle ROIs. PaddleOCR and RapidOCR default
    /// to [`LimitType::Min`] because they target document scans; applied to a
    /// wide, short subtitle strip that rule *upscales* — a 1104x223 crop at
    /// `min`/736 becomes 3648x736, roughly 19x the pixels of the `max`/960
    /// result, for no accuracy gain.
    #[default]
    Max,
    /// Ensure the **shorter** side reaches `limit_side_len`, upscaling when
    /// needed. Document-scan behaviour; see the warning on [`LimitType::Max`].
    Min,
}

/// How a detected box's confidence is computed from the probability map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScoreMode {
    /// Mean probability over the box's axis-aligned bounding rect. One pass
    /// over a rectangle, no polygon rasterization.
    #[default]
    Fast,
    /// Mean probability inside the rotated quad itself. More faithful for
    /// steeply rotated text, measurably slower.
    Slow,
}

/// Detection model parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetSpec {
    /// Channel order the model expects.
    #[serde(default)]
    pub channel_order: ChannelOrder,
    /// Multiplier applied to raw `u8` samples before mean/std (`1/255`).
    #[serde(default = "default_scale")]
    pub scale: f32,
    /// Per-channel mean, in the model's channel order.
    #[serde(default = "default_det_mean")]
    pub mean: [f32; 3],
    /// Per-channel standard deviation, in the model's channel order.
    #[serde(default = "default_det_std")]
    pub std: [f32; 3],
    /// Side-length budget; see [`LimitType`].
    #[serde(default = "default_limit_side_len")]
    pub limit_side_len: u32,
    /// Which side `limit_side_len` constrains.
    #[serde(default)]
    pub limit_type: LimitType,
    /// Both input extents are rounded to a multiple of this. The DB backbone
    /// downsamples by 32, so anything else makes MNN pad internally.
    #[serde(default = "default_align")]
    pub align: u32,
    /// Probability above which a pixel is considered text.
    #[serde(default = "default_thresh")]
    pub thresh: f32,
    /// Mean-probability floor for a whole box.
    #[serde(default = "default_box_thresh")]
    pub box_thresh: f32,
    /// Vatti expansion applied to each detected quad.
    #[serde(default = "default_unclip_ratio")]
    pub unclip_ratio: f32,
    /// Upper bound on connected components considered per frame.
    #[serde(default = "default_max_candidates")]
    pub max_candidates: usize,
    /// How box confidence is computed.
    #[serde(default)]
    pub score_mode: ScoreMode,
    /// Boxes whose shorter side falls below this (in detector pixels) are
    /// dropped as noise.
    #[serde(default = "default_min_box_side")]
    pub min_box_side: f32,
}

/// Recognition model parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecSpec {
    /// Channel order the model expects.
    #[serde(default)]
    pub channel_order: ChannelOrder,
    /// Multiplier applied to raw `u8` samples before mean/std (`1/255`).
    #[serde(default = "default_scale")]
    pub scale: f32,
    /// Per-channel mean. PP-OCR recognizers normalize to `[-1, 1]`.
    #[serde(default = "default_rec_mean")]
    pub mean: [f32; 3],
    /// Per-channel standard deviation.
    #[serde(default = "default_rec_std")]
    pub std: [f32; 3],
    /// Fixed input height every crop is scaled to.
    #[serde(default = "default_rec_height")]
    pub height: u32,
    /// Allowed input widths, ascending. A crop is padded up to the smallest
    /// bucket that fits; anything wider than the last bucket is squeezed into
    /// it. Keeping this list short is what keeps MNN's arena flat.
    #[serde(default = "default_width_buckets")]
    pub width_buckets: Vec<u32>,
    /// Allowed batch sizes, ascending. Same reasoning as the width buckets.
    #[serde(default = "default_batch_buckets")]
    pub batch_buckets: Vec<u32>,
    /// CTC blank label index. PaddleOCR puts the blank first.
    #[serde(default)]
    pub blank_index: usize,
    /// Whether a space character is appended after the charset entries, as
    /// PaddleOCR's `CTCLabelDecode` does when `use_space_char` is set.
    #[serde(default = "default_true")]
    pub has_space_char: bool,
    // No confidence floor lives here. There used to be a `min_score`, defaulted
    // to 0.3 and documented as the recommended is-this-text signal, which
    // nothing in the repo ever read. The single per-line confidence gate is
    // `gr-ocr`'s `confidence_threshold`; a second floor in the engine would
    // compound with it invisibly, which is the `min_det_confidence` mistake
    // recorded in AGENTS.md one stage later.
}

/// A complete model set: which family, which tier, and both stages' parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelManifest {
    /// Model family, e.g. `ppocr-v6`. Informational — the pipeline is driven by
    /// the fields below, not by this string.
    #[serde(default = "default_family")]
    pub family: String,
    /// Tier within the family, e.g. `small`. Informational.
    #[serde(default = "default_tier")]
    pub tier: String,
    /// Detection parameters.
    #[serde(default)]
    pub det: DetSpec,
    /// Recognition parameters.
    #[serde(default)]
    pub rec: RecSpec,
    /// Directory the manifest was loaded from; filled in by [`Self::for_dir`].
    #[serde(skip)]
    pub dir: PathBuf,
}

impl Default for DetSpec {
    fn default() -> Self {
        Self {
            channel_order: ChannelOrder::default(),
            scale: default_scale(),
            mean: default_det_mean(),
            std: default_det_std(),
            limit_side_len: default_limit_side_len(),
            limit_type: LimitType::default(),
            align: default_align(),
            thresh: default_thresh(),
            box_thresh: default_box_thresh(),
            unclip_ratio: default_unclip_ratio(),
            max_candidates: default_max_candidates(),
            score_mode: ScoreMode::default(),
            min_box_side: default_min_box_side(),
        }
    }
}

impl Default for RecSpec {
    fn default() -> Self {
        Self {
            channel_order: ChannelOrder::default(),
            scale: default_scale(),
            mean: default_rec_mean(),
            std: default_rec_std(),
            height: default_rec_height(),
            width_buckets: default_width_buckets(),
            batch_buckets: default_batch_buckets(),
            blank_index: 0,
            has_space_char: true,
        }
    }
}

impl Default for ModelManifest {
    fn default() -> Self {
        Self {
            family: default_family(),
            tier: default_tier(),
            det: DetSpec::default(),
            rec: RecSpec::default(),
            dir: PathBuf::new(),
        }
    }
}

impl ModelManifest {
    /// Points the built-in configuration at a models directory.
    ///
    /// The tuning is not read from disk. Every value lives in the `Default`
    /// impls above, where it sits next to the measurement that justifies it and
    /// is checked by the compiler; a directory only has to contain the three
    /// files named by [`DET_FILE`], [`REC_FILE`], and [`CHARSET_FILE`].
    ///
    /// # Errors
    /// Returns [`EngineError::Manifest`] if the built-in configuration is
    /// inconsistent, or a named file is missing from `dir`.
    pub fn for_dir(dir: &Path) -> EngineResult<Self> {
        let config = Self {
            dir: dir.to_path_buf(),
            ..Self::default()
        };
        config.validate()?;
        for path in [config.det_path(), config.rec_path(), config.charset_path()] {
            if !path.is_file() {
                return Err(EngineError::Manifest(format!(
                    "{} is missing",
                    path.display()
                )));
            }
        }
        Ok(config)
    }

    /// Absolute path to the detection weights.
    #[must_use]
    pub fn det_path(&self) -> PathBuf {
        self.dir.join(DET_FILE)
    }

    /// Absolute path to the recognition weights.
    #[must_use]
    pub fn rec_path(&self) -> PathBuf {
        self.dir.join(REC_FILE)
    }

    /// Absolute path to the charset file.
    #[must_use]
    pub fn charset_path(&self) -> PathBuf {
        self.dir.join(CHARSET_FILE)
    }

    /// Checks the invariants the pipeline relies on.
    ///
    /// # Errors
    /// Returns [`EngineError::Manifest`] describing the first problem found.
    pub fn validate(&self) -> EngineResult<()> {
        let bad = |what: String| Err(EngineError::Manifest(what));

        if self.det.align == 0 {
            return bad("det.align must be greater than 0".into());
        }
        if self.det.limit_side_len < self.det.align {
            return bad(format!(
                "det.limit_side_len ({}) is below det.align ({})",
                self.det.limit_side_len, self.det.align
            ));
        }
        if !(0.0..=1.0).contains(&self.det.thresh) {
            return bad(format!("det.thresh ({}) must be in 0..=1", self.det.thresh));
        }
        if !(0.0..=1.0).contains(&self.det.box_thresh) {
            return bad(format!(
                "det.box_thresh ({}) must be in 0..=1",
                self.det.box_thresh
            ));
        }
        if self.det.unclip_ratio <= 0.0 {
            return bad(format!(
                "det.unclip_ratio ({}) must be positive",
                self.det.unclip_ratio
            ));
        }
        if self.det.std.contains(&0.0) || self.rec.std.contains(&0.0) {
            return bad("normalization std must not contain zero".into());
        }
        if self.rec.height == 0 {
            return bad("rec.height must be greater than 0".into());
        }
        if self.rec.width_buckets.is_empty() {
            return bad("rec.width_buckets must not be empty".into());
        }
        if self.rec.batch_buckets.is_empty() {
            return bad("rec.batch_buckets must not be empty".into());
        }
        if !is_ascending(&self.rec.width_buckets) {
            return bad("rec.width_buckets must be ascending and free of duplicates".into());
        }
        if !is_ascending(&self.rec.batch_buckets) {
            return bad("rec.batch_buckets must be ascending and free of duplicates".into());
        }
        if self.rec.width_buckets.first() == Some(&0) || self.rec.batch_buckets.first() == Some(&0)
        {
            return bad("bucket tables must not contain 0".into());
        }
        Ok(())
    }

    /// One recognition input shape: NCHW, 3 channels, at the manifest's fixed
    /// recognition height. The single place that layout is written down, so a
    /// model family with a different channel count or ordering changes here
    /// and nowhere else.
    ///
    /// # Errors
    /// Returns [`crate::EngineError::Manifest`] if the extents are not a valid
    /// shape.
    pub fn rec_shape(&self, batch: u32, width: u32) -> EngineResult<crate::tensor::Shape> {
        crate::tensor::Shape::nchw(batch as usize, 3, self.rec.height as usize, width as usize)
    }

    /// The smallest configured recognition shape — the first batch bucket at
    /// the first width bucket. `validate` guarantees both tables are non-empty,
    /// ascending, and 0-free, so this is always the true minimum.
    ///
    /// # Errors
    /// As [`ModelManifest::rec_shape`].
    pub fn smallest_rec_shape(&self) -> EngineResult<crate::tensor::Shape> {
        self.rec_shape(
            self.rec.batch_buckets.first().copied().unwrap_or(1),
            self.rec
                .width_buckets
                .first()
                .copied()
                .unwrap_or(self.rec.height),
        )
    }

    /// Every input shape the detector may ask a backend for.
    ///
    /// Detection input size depends on the frame, so this is empty: the
    /// detector prepares shapes lazily and the pool stays open. See
    /// `detector.rs` for why that is bounded in practice.
    pub fn rec_shapes(&self) -> EngineResult<Vec<crate::tensor::Shape>> {
        let mut shapes =
            Vec::with_capacity(self.rec.width_buckets.len() * self.rec.batch_buckets.len());
        for batch in &self.rec.batch_buckets {
            for width in &self.rec.width_buckets {
                shapes.push(self.rec_shape(*batch, *width)?);
            }
        }
        Ok(shapes)
    }
}

fn is_ascending(values: &[u32]) -> bool {
    values.windows(2).all(|w| w[0] < w[1])
}

fn default_family() -> String {
    "ppocr-v6".to_string()
}
fn default_tier() -> String {
    "small".to_string()
}
fn default_scale() -> f32 {
    1.0 / 255.0
}
fn default_det_mean() -> [f32; 3] {
    [0.485, 0.456, 0.406]
}
fn default_det_std() -> [f32; 3] {
    [0.229, 0.224, 0.225]
}
fn default_rec_mean() -> [f32; 3] {
    [0.5, 0.5, 0.5]
}
fn default_rec_std() -> [f32; 3] {
    [0.5, 0.5, 0.5]
}
/// 640 was measured on `tweaks/gta3de` alone, where 640 and 960 both read CER 0
/// and 640 was cheaper. That corpus is two frames of one font at one size, and
/// it could not distinguish them: on `tweaks/broken-sword-…` and
/// `tweaks/call-of-duty-2` the same 640 reads **CER 0.163** against 960's
/// **0.030**. The frames it loses are the ones whose ROI is large enough that
/// capping the long side at 640 halves the glyph height — dropped words, and
/// diacritics eaten off `ę` and `ł`.
///
/// Sweep across both games, everything else at defaults:
/// 480 → 0.242, 640 → 0.163, 736 → 0.163, **960 → 0.030**, 1280 → 0.036,
/// 1600 → 0.036. Non-monotonic and shallow past 960, so 960 is the knee rather
/// than the start of a trend. It costs ~7ms and, per ROI, between +1MB
/// (broken-sword) and +54MB (gta3de) of peak RSS.
///
/// Do not re-tune this against a single game. That is exactly how 640 shipped.
fn default_limit_side_len() -> u32 {
    960
}
fn default_align() -> u32 {
    32
}
fn default_thresh() -> f32 {
    0.2
}
fn default_box_thresh() -> f32 {
    0.45
}
fn default_unclip_ratio() -> f32 {
    1.4
}
fn default_max_candidates() -> usize {
    3000
}
fn default_min_box_side() -> f32 {
    3.0
}
fn default_rec_height() -> u32 {
    48
}
/// The last entry is an aspect-ratio cap, not just a memory bound: a crop wider
/// than it is **squeezed into it** by `rec_preprocess::fill`, so at
/// [`default_rec_height`] 48 a top bucket of 640 refuses any line thinner than
/// 1:13.3 and compresses the rest. PaddleOCR and RapidOCR never do this — they
/// grow each batch's width to its widest crop and only zero-pad.
///
/// 640 was measured on `tweaks/gta3de`, whose lines squash ~1.9x and still read
/// CER 0, so the cap looked free. It is not. With `limit_side_len` at 960, over
/// `tweaks/broken-sword-…` + `tweaks/call-of-duty-2`:
/// 640 → 0.030, **960 → 0.014**, 1280 → 0.014, 1600 → 0.019, 2048 → 0.016.
/// The characters 640 loses are mid-word ones the squash merges into a
/// neighbour — `ruszać`→`uszać`, `rola`→`roa`, `mnie`→`mni`.
///
/// 960 rather than 1280 because they tie on accuracy and 960 is one bucket
/// cheaper. Past 1280 it gets worse, not better: a short line padded into a very
/// wide bucket is mostly zeros.
///
/// 1280 and 1600 were added for `tweaks/mafia-2`, whose long line measures
/// 1565x39 (aspect ~40:1, natural width ~1926 at height 48). Squeezed into 960
/// it is a 2.0x horizontal squash of thin serif strokes: the recognizer reads
/// `p       sk` at confidence 0.40, and production's 0.6 confidence gate then
/// deletes the whole line — a two-line subtitle surfaces as one. Appending the
/// two buckets instead of jumping the cap straight to 1600 keeps the ladder's
/// smallest-fits rule honest: broken-sword's `ochronił` (natural width just over
/// 960) reads perfectly in the 1280 bucket but loses the `ł` when padded into
/// 1600, while mafia-2's line only becomes readable at 1600 (confidence 0.98).
/// Full four-game corpus, everything else at defaults:
/// 960 cap → 0.0872, **+1280+1600 → 0.0094**. The recognizer reuses one
/// session across these shapes; its arena grows when a wider shape is used.
fn default_width_buckets() -> Vec<u32> {
    vec![160, 240, 320, 480, 640, 960, 1280, 1600]
}
/// One line per call. Batching two lines saved ~1ms and cost ~11MB, which is
/// the wrong side of the trade for a pipeline that already runs each ROI on its
/// own tick.
fn default_batch_buckets() -> Vec<u32> {
    vec![1]
}
fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_pp_ocrv6_small_published_values() {
        let m = ModelManifest::default();
        assert_eq!(m.det.mean, [0.485, 0.456, 0.406]);
        assert_eq!(m.det.std, [0.229, 0.224, 0.225]);
        assert!((m.det.thresh - 0.2).abs() < f32::EPSILON);
        assert!((m.det.box_thresh - 0.45).abs() < f32::EPSILON);
        assert!((m.det.unclip_ratio - 1.4).abs() < f32::EPSILON);
        assert_eq!(m.rec.height, 48);
        assert_eq!(m.rec.blank_index, 0);
    }

    #[test]
    fn limit_type_defaults_to_max_not_paddles_min() {
        // A `min` default would upscale a wide subtitle strip by ~3x per side.
        assert_eq!(ModelManifest::default().det.limit_type, LimitType::Max);
    }

    #[test]
    fn a_minimal_manifest_fills_in_every_default() {
        let json = r#"{ "family": "ppocr-v6", "tier": "tiny" }"#;
        let m: ModelManifest = serde_json::from_str(json).expect("parses");
        assert_eq!(m.tier, "tiny");
        assert_eq!(m.rec.width_buckets, default_width_buckets());
        assert_eq!(m.rec.batch_buckets, default_batch_buckets());
        m.validate().expect("defaults are valid");
    }

    #[test]
    fn round_trips_through_json() {
        let mut m = ModelManifest::default();
        m.rec.width_buckets = vec![192, 384];
        let text = serde_json::to_string(&m).expect("serializes");
        let back: ModelManifest = serde_json::from_str(&text).expect("parses");
        assert_eq!(back.rec.width_buckets, vec![192, 384]);
        assert_eq!(back, m);
    }

    #[test]
    fn validate_rejects_unsorted_buckets_and_bad_thresholds() {
        let mut m = ModelManifest::default();
        m.rec.width_buckets = vec![320, 160];
        assert!(m.validate().is_err());

        let mut m = ModelManifest::default();
        m.rec.width_buckets = vec![160, 160];
        assert!(m.validate().is_err());

        let mut m = ModelManifest::default();
        m.det.thresh = 1.5;
        assert!(m.validate().is_err());

        let mut m = ModelManifest::default();
        m.det.std = [0.0, 1.0, 1.0];
        assert!(m.validate().is_err());

        let mut m = ModelManifest::default();
        m.det.unclip_ratio = 0.0;
        assert!(m.validate().is_err());
    }

    #[test]
    fn rec_shapes_covers_the_full_bucket_cross_product() {
        let mut m = ModelManifest::default();
        m.rec.width_buckets = vec![160, 320];
        m.rec.batch_buckets = vec![1, 4];
        let shapes = m.rec_shapes().expect("valid shapes");
        assert_eq!(shapes.len(), 4);
        assert!(shapes
            .iter()
            .all(|s| s.dim(1) == Some(3) && s.dim(2) == Some(48)));
    }

    #[test]
    fn paths_resolve_against_the_manifest_directory() {
        let m = ModelManifest {
            dir: PathBuf::from("models"),
            ..ModelManifest::default()
        };
        assert_eq!(m.det_path(), PathBuf::from("models").join("det.mnn"));
        assert_eq!(m.charset_path(), PathBuf::from("models").join("keys.txt"));
    }
}
