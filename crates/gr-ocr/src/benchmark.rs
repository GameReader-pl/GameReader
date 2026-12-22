//! OCR benchmark framework — CPU + peak memory + CER across a sweep of
//! engine settings.
//!
//! The bench drives a configurable list of `EngineConfig`s over a set of
//! images (typically the `tweaks/gta3de/` set with ground-truth `.txt`
//! sidecars) against the real MNN engine and reports per-iteration timings,
//! process CPU usage, peak RSS, and — when ground truth is present — the
//! character error rate and rapidfuzz similarity ratio.
//!
//! The core is pure logic; no Tauri / I/O coupling. Runners (CLI example,
//! Tauri command, integration tests) feed inputs in and read results out.

use std::fs;
use std::path::{Path, PathBuf};
// Only the sweep driver times anything, and that is engine-gated.
#[cfg(feature = "mnn")]
use std::time::Instant;

use gr_core::RoiPreset;
#[cfg(feature = "mnn")]
use gr_rapidfuzz::common::LevenshteinWeightTable;
#[cfg(feature = "mnn")]
use gr_rapidfuzz::distance::levenshtein as rf_levenshtein;
#[cfg(feature = "mnn")]
use gr_rapidfuzz::fuzz::ratio as rf_ratio;
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use specta::Type;

/// A single engine configuration tweak under test. Every field is `Option`
/// so an OFAT sweep can vary one knob at a time while the rest stay at
/// `None` (= production default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
pub struct EngineConfig {
    pub name: String,
    /// `InferenceConfig::thread_count`. `None` ⇒ production default (4).
    pub thread_count: Option<u32>,
    /// `DetOptions::max_side_len`. `None` ⇒ production default (480).
    pub max_side_len: Option<u32>,
    /// `DetOptions::score_threshold`. `None` ⇒ production default (0.3).
    pub score_threshold: Option<f32>,
    /// `RecOptions::batch_size`. `None` ⇒ production default (4).
    pub batch_size: Option<u32>,
    /// `RecOptions::enable_batch`. `None` ⇒ production default (true).
    pub enable_batch: Option<bool>,
    /// `RecOptions::target_height`. `None` ⇒ production default (48).
    pub target_height: Option<u32>,
}

impl EngineConfig {
    #[must_use]
    pub fn baseline() -> Self {
        Self {
            name: "baseline".to_owned(),
            ..Self::default()
        }
    }

    /// Human-readable description of the one knob this config varies from
    /// the baseline. `name` (e.g. "thread_count=8") is the canonical id;
    /// this is the column shown in the report's "change" cell.
    #[must_use]
    pub fn change_description(&self) -> String {
        let mut parts = Vec::new();
        if let Some(v) = self.thread_count {
            parts.push(format!("thread_count={v}"));
        }
        if let Some(v) = self.max_side_len {
            parts.push(format!("max_side_len={v}"));
        }
        if let Some(v) = self.score_threshold {
            parts.push(format!("score_threshold={v:.2}"));
        }
        if let Some(v) = self.batch_size {
            parts.push(format!("batch_size={v}"));
        }
        if let Some(v) = self.enable_batch {
            parts.push(format!("enable_batch={v}"));
        }
        if let Some(v) = self.target_height {
            parts.push(format!("target_height={v}"));
        }
        if parts.is_empty() {
            "default".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

/// One image to recognize. The prepared crop is what the OCR engine
/// actually sees; the ground-truth text is optional (`None` ⇒ CER is
/// reported as `N/A`).
#[derive(Debug, Clone)]
pub struct BenchImage {
    pub name: String,
    pub source_path: PathBuf,
    pub prepared: DynamicImage,
    pub ground_truth: Option<String>,
}

/// Everything the bench needs to know to run a sweep.
#[derive(Debug, Clone)]
pub struct BenchConfig {
    pub images: Vec<BenchImage>,
    pub configs: Vec<EngineConfig>,
    pub warmup: usize,
    pub iterations: usize,
    pub models_dir: PathBuf,
}

/// The default OFAT sweep — one knob at a time around the production
/// defaults. See plan §"Default sweep".
#[must_use]
pub fn default_ofat(defaults: &EngineConfig) -> Vec<EngineConfig> {
    let mut out = vec![defaults.clone()];
    // `thread_count=1` is deliberately not swept: it's single-threaded MNN
    // inference, 2-3x slower per call than the default, and never the
    // fastest config — including it just makes every grid slower to run for
    // a result nobody picks. Still a legal `EngineConfig.thread_count` value
    // via `--custom` if you want it.
    for v in [2u32, 4, 8] {
        if Some(v) != defaults.thread_count {
            let mut c = defaults.clone();
            c.thread_count = Some(v);
            c.name = format!("thread_count={v}");
            out.push(c);
        }
    }
    // `max_side_len=320` downscales the detector's input enough to blur text
    // box boundaries — the recognizer still gets a full-resolution crop, but
    // a less precise box clips or merges characters, so recognition
    // measurably regresses (not just slower). Dropped for the same reason
    // as the other axis values above; still legal via `--custom`.
    for v in [480u32, 640, 960] {
        if Some(v) != defaults.max_side_len {
            let mut c = defaults.clone();
            c.max_side_len = Some(v);
            c.name = format!("max_side_len={v}");
            out.push(c);
        }
    }
    // `batch_size=1` and `enable_batch=false` are both dropped for the same
    // reason as `thread_count=1`: a batch of 1 gets none of batching's
    // throughput benefit, and `enable_batch=false` is always worse than
    // `true` once anything is actually batched — neither has ever won a
    // sweep, they just add configs. Both are still legal via `--custom`.
    for v in [2u32, 4, 8] {
        if Some(v) != defaults.batch_size {
            let mut c = defaults.clone();
            c.batch_size = Some(v);
            c.enable_batch = Some(true);
            c.name = format!("batch_size={v}, enable_batch=true");
            out.push(c);
        }
    }
    for v in [32u32, 48] {
        if Some(v) != defaults.target_height {
            let mut c = defaults.clone();
            c.target_height = Some(v);
            c.name = format!("target_height={v}");
            out.push(c);
        }
    }
    for v in [0.3f32, 0.5] {
        if Some(v) != defaults.score_threshold {
            let mut c = defaults.clone();
            c.score_threshold = Some(v);
            c.name = format!("score_threshold={v:.2}");
            out.push(c);
        }
    }
    out
}

impl BenchConfig {
    /// The default OFAT sweep — one knob at a time around the production
    /// defaults. Delegates to the free function so the same logic is
    /// reachable from `BenchConfig::grid` without taking a borrow.
    #[must_use]
    pub fn default_ofat(defaults: &EngineConfig) -> Vec<EngineConfig> {
        default_ofat(defaults)
    }

    /// Every cartesian product of the sweep axes — the full grid. Total
    /// = `3 * 3 * 3 * 2 * 2 = 108` combos at the default axes (+1
    /// baseline = 109). Each combo reloads the MNN models, so a full sweep
    /// takes minutes — designed for unattended runs over many images, not
    /// interactive use.
    #[must_use]
    pub fn full_grid(defaults: &EngineConfig) -> Vec<EngineConfig> {
        grid_combinations(defaults, GridLevel::Full)
    }

    /// A smaller grid that drops `max_side_len=960` (wasteful on small
    /// subtitles). Total = `3 * 2 * 3 * 2 * 2 = 72` (+1 baseline = 73).
    /// Still exhaustive across the meaningful axes, ~1.5× faster than full.
    #[must_use]
    pub fn quick_grid(defaults: &EngineConfig) -> Vec<EngineConfig> {
        grid_combinations(defaults, GridLevel::Quick)
    }

    /// Generate a sweep based on the chosen grid level.
    #[must_use]
    pub fn grid(defaults: &EngineConfig, level: GridLevel) -> Vec<EngineConfig> {
        grid_combinations(defaults, level)
    }
}

/// Which grid the user asked for. Drives the `[&str]` axes we sweep over.
/// None of the three sweep `thread_count=1`, `batch_size=1`,
/// `enable_batch=false`, `target_height=64`, or `max_side_len=320` — each is
/// either strictly slower with no accuracy upside (single-threaded,
/// unbatched, a taller recognizer input), measurably worse on CER (a
/// downscaled detector input blurs box boundaries and clips characters), or
/// has simply never won a sweep — so including them only slows every grid
/// down for a result nobody picks. All five are still legal `EngineConfig`
/// values via `--custom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridLevel {
    /// OFAT (legacy default) — one knob at a time around the production
    /// defaults. 14 combos including the baseline.
    Ofat,
    /// Drop the always-wasteful axes. 73 combos including the baseline.
    Quick,
    /// Every combination of every axis. 109 combos including the baseline.
    Full,
}

fn grid_combinations(defaults: &EngineConfig, level: GridLevel) -> Vec<EngineConfig> {
    // The baseline config (production defaults) is always prepended so
    // `find_best_without_loss` has a known anchor and the report's
    // "speedup_vs_baseline" column has a non-NaN row.
    let mut out = vec![defaults.clone()];
    match level {
        // OFAT — keep the original one-knob-at-a-time sweep. ~14 configs
        // (baseline + 3 thread_count + 3 max_side_len + 3 batch_size +
        // 2 target_height + 2 score_threshold, modulo any that overlap the
        // baseline).
        GridLevel::Ofat => {
            out.extend(default_ofat(defaults).into_iter().skip(1));
        }
        GridLevel::Quick => {
            let (thread, max_side, batch, height, score) = (
                vec!["2", "4", "8"],
                vec!["480", "640"],
                vec!["2", "4", "8"],
                vec!["32", "48"],
                vec!["0.30", "0.50"],
            );
            out.extend(generate_combinations(
                defaults, &thread, &max_side, &batch, &height, &score,
            ));
        }
        GridLevel::Full => {
            let (thread, max_side, batch, height, score) = (
                vec!["2", "4", "8"],
                vec!["480", "640", "960"],
                vec!["2", "4", "8"],
                vec!["32", "48"],
                vec!["0.30", "0.50"],
            );
            out.extend(generate_combinations(
                defaults, &thread, &max_side, &batch, &height, &score,
            ));
        }
    }
    out
}

/// `thread` is outermost since it's the only axis that forces a real model
/// reload (see [`thread_count_of`]) — every other axis is a cheap in-place
/// `set_options` regardless of nesting order, so their relative order here
/// only affects how the config `name`s read, not sweep speed.
///
/// `enable_batch` isn't swept at all — always `true`. Like `thread_count=1`
/// and `batch_size=1`, `enable_batch=false` never wins (batching, once
/// anything is actually batched, is never worse) so it only added configs
/// without ever changing the answer. Still legal via `--custom`.
fn generate_combinations(
    defaults: &EngineConfig,
    thread: &[&str],
    max_side: &[&str],
    batch: &[&str],
    height: &[&str],
    score: &[&str],
) -> Vec<EngineConfig> {
    let total = thread.len() * max_side.len() * batch.len() * height.len() * score.len();
    let mut out = Vec::with_capacity(total);
    for t in thread {
        for m in max_side {
            for b in batch {
                for h in height {
                    for s in score {
                        let mut c = defaults.clone();
                        c.thread_count = Some(t.parse().unwrap_or(4));
                        c.max_side_len = Some(m.parse().unwrap_or(480));
                        c.batch_size = Some(b.parse().unwrap_or(4));
                        c.enable_batch = Some(true);
                        c.target_height = Some(h.parse().unwrap_or(48));
                        c.score_threshold = Some(s.parse().unwrap_or(0.3));
                        c.name = format!("tc{t}_msl{m}_bs{b}_th{h}_st{s}");
                        out.push(c);
                    }
                }
            }
        }
    }
    out
}

/// Load one dataset directory.
fn load_one_dataset(dir: &Path, prefix: Option<&str>) -> Result<Vec<BenchImage>, String> {
    let mut images = load_dataset(dir)?;
    if let Some(prefix) = prefix {
        for img in &mut images {
            img.name = format!("{prefix}/{}", img.name);
        }
    }
    Ok(images)
}

/// Load multiple `tweaks`-style directories. Each image's `name` is
/// prefixed with its source directory's basename so cross-dataset
/// metrics stay uniquely identified in the CSV. The first dataset's
/// `preset.json` wins (the live session would only have one preset
/// anyway); when per-game presets differ, run the bench per-game.
pub fn load_datasets(dirs: &[PathBuf]) -> Result<Vec<BenchImage>, String> {
    if dirs.is_empty() {
        return Err("no dataset directories given".into());
    }
    let mut out = Vec::new();
    for dir in dirs {
        let prefix = dir.file_name().and_then(|s| s.to_str()).map(str::to_owned);
        let mut images = load_one_dataset(dir, prefix.as_deref())?;
        out.append(&mut images);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    if out.is_empty() {
        return Err(format!("no PNGs found in any of {} dirs", dirs.len()));
    }
    Ok(out)
}

/// One measured iteration: per-stage wall-clock + sampled CPU+RSS + CER.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BenchIteration {
    pub total_ms: f64,
    pub det_ms: f64,
    pub rec_ms: f64,
    pub cpu_pct: f32,
    pub rss_mb: f64,
    pub virtual_mb: f64,
    pub detected_lines: u32,
    pub cer: Option<f64>,
    pub similarity: Option<f64>,
}

/// Result for one image under one engine config (includes all measured
/// iterations + derived stats).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ImageBenchResult {
    pub image: String,
    pub iterations: Vec<BenchIteration>,
    pub mean_total_ms: f64,
    pub p95_total_ms: f64,
    pub mean_det_ms: f64,
    pub mean_rec_ms: f64,
    pub mean_cpu_pct: f32,
    pub peak_rss_mb: f64,
    pub peak_virtual_mb: f64,
    pub mean_cer: Option<f64>,
    pub mean_similarity: Option<f64>,
}

/// Result for one engine config across all images. The `error` field is
/// `Some` when the combo refused to load (e.g. invalid settings) so the
/// rest of the metrics stay `0.0`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BenchResult {
    pub config: EngineConfig,
    pub per_image: Vec<ImageBenchResult>,
    pub grand_mean_total_ms: f64,
    pub grand_p95_total_ms: f64,
    pub grand_peak_rss_mb: f64,
    pub grand_mean_cer: Option<f64>,
    pub error: Option<String>,
}

/// A complete benchmark run — every config × every image. The MD summary
/// canvas reducer uses this directly.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Default)]
pub struct BenchSummary {
    pub configs: Vec<BenchResult>,
    pub baseline: Option<String>,
    pub started_at: String,
    pub finished_at: String,
    pub images: Vec<BenchImageMeta>,
    pub models_dir: Option<String>,
}

/// Metadata about an image included in the run, surfaced in the report so
/// the operator can audit which images were swept.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BenchImageMeta {
    pub name: String,
    pub source_path: String,
    pub prepared_size: [u32; 2],
    pub has_ground_truth: bool,
}

impl BenchSummary {
    /// Outer report: aggregated metric per config. Uses the first `configs`
    /// entry as the baseline when no explicit `baseline` is set.
    #[must_use]
    pub fn aggregated(&self) -> Vec<AggregatedRow> {
        let baseline_idx = self
            .baseline
            .as_ref()
            .and_then(|name| self.configs.iter().position(|c| &c.config.name == name))
            .unwrap_or(0);
        let baseline = self.configs.get(baseline_idx);

        let mut rows: Vec<AggregatedRow> = self
            .configs
            .iter()
            .map(|c| {
                let speedup = baseline
                    .filter(|b| b.grand_mean_total_ms > 0.0)
                    .map(|b| b.grand_mean_total_ms / c.grand_mean_total_ms.max(0.0001));
                let rss_delta = baseline.map(|b| c.grand_peak_rss_mb - b.grand_peak_rss_mb);
                let cer_delta = match (baseline.and_then(|b| b.grand_mean_cer), c.grand_mean_cer) {
                    (Some(b), Some(v)) => Some(v - b),
                    _ => None,
                };
                AggregatedRow {
                    name: c.config.name.clone(),
                    change: c.config.change_description(),
                    mean_total_ms: c.grand_mean_total_ms,
                    p95_total_ms: c.grand_p95_total_ms,
                    peak_rss_mb: c.grand_peak_rss_mb,
                    mean_cer: c.grand_mean_cer,
                    speedup_vs_baseline: speedup,
                    rss_delta_vs_baseline_mb: rss_delta,
                    cer_delta_vs_baseline: cer_delta,
                    error: c.error.clone(),
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            a.mean_total_ms
                .partial_cmp(&b.mean_total_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rows
    }

    /// Fastest config whose `mean_cer` does not regress beyond
    /// `cer_tolerance` (relative — `0.0` = strict no-loss, `0.05` =
    /// allow 5% CER regression vs the baseline). Returns the baseline
    /// itself when nothing else qualifies. Configs without CER data
    /// are excluded (we can't claim "no accuracy loss" without a
    /// measurement) — only the baseline is always included so it
    /// always appears in the result. Falls back to the first config
    /// when `baseline` doesn't name one present in the summary
    /// (common for full-grid sweeps where every config is named
    /// after its knobs rather than `"baseline"`).
    #[must_use]
    pub fn find_best_without_loss(
        &self,
        baseline: &str,
        cer_tolerance: f64,
    ) -> Option<AggregatedRow> {
        let aggregated = self.aggregated();
        let baseline_row = aggregated
            .iter()
            .find(|r| r.name == baseline)
            .cloned()
            .or_else(|| aggregated.first().cloned())?;
        let baseline_cer = baseline_row.mean_cer.unwrap_or(f64::INFINITY);
        let allowed = baseline_cer * (1.0 + cer_tolerance);
        let baseline_name = baseline_row.name.clone();
        aggregated
            .into_iter()
            .filter(|r| {
                r.error.is_none()
                    && (r.name == baseline_name || r.mean_cer.is_some_and(|cer| cer <= allowed))
            })
            .min_by(|a, b| {
                a.mean_total_ms
                    .partial_cmp(&b.mean_total_ms)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .or(Some(baseline_row))
    }

    /// Pareto frontier — every config that is not strictly worse than
    /// another on both `mean_total_ms` (lower) and `mean_cer` (lower).
    /// Sorted by `mean_total_ms` ascending. Excludes configs with an
    /// error. When two configs are equally fast + accurate, the one
    /// with lower RSS wins ties.
    #[must_use]
    pub fn pareto_frontier(&self) -> Vec<AggregatedRow> {
        let rows = self.aggregated();
        let valid: Vec<&AggregatedRow> = rows.iter().filter(|r| r.error.is_none()).collect();
        let mut frontier = Vec::new();
        for a in &valid {
            let dominated = valid.iter().any(|b| {
                b.mean_total_ms <= a.mean_total_ms
                    && (b.mean_cer.unwrap_or(f64::INFINITY) <= a.mean_cer.unwrap_or(f64::INFINITY))
                    && (b.mean_total_ms < a.mean_total_ms
                        || b.mean_cer.unwrap_or(f64::INFINITY)
                            < a.mean_cer.unwrap_or(f64::INFINITY))
            });
            if !dominated {
                frontier.push((*a).clone());
            }
        }
        frontier.sort_by(|a, b| {
            a.mean_total_ms
                .partial_cmp(&b.mean_total_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        frontier
    }
}

/// One row of the summary table — sorted by `mean_total_ms` ascending.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct AggregatedRow {
    pub name: String,
    pub change: String,
    pub mean_total_ms: f64,
    pub p95_total_ms: f64,
    pub peak_rss_mb: f64,
    pub mean_cer: Option<f64>,
    pub speedup_vs_baseline: Option<f64>,
    pub rss_delta_vs_baseline_mb: Option<f64>,
    pub cer_delta_vs_baseline: Option<f64>,
    pub error: Option<String>,
}

/// Runtime knobs for `ec`. Only `thread_count` lives here; every other axis is
/// applied in place, which is why a sweep reloads solely on a thread change.
#[cfg(feature = "mnn")]
fn engine_options_for(cfg: &EngineConfig) -> crate::engine::EngineOptions {
    crate::engine::EngineOptions {
        thread_count: cfg
            .thread_count
            .unwrap_or_else(crate::engine::default_thread_count),
        ..Default::default()
    }
}

/// Overlay `ec`'s detection knobs onto whatever the model manifest specified.
///
/// The manifest stays the source of truth: a sweep varies the axes it names and
/// inherits everything else (normalization, unclip ratio, channel order) from
/// the model set, so a benchmark cannot silently measure a configuration the
/// production engine would never use.
///
/// `score_threshold` maps to `box_thresh`. Under this engine that is a live
/// knob, because box scores are real mean-probability measurements; under
/// `ocr-rs` it was unreachable, since every box was scored a hardcoded `1.0`.
#[cfg(feature = "mnn")]
fn apply_det_config(spec: &mut gr_ocr_engine::DetSpec, ec: &EngineConfig) {
    if let Some(v) = ec.max_side_len {
        spec.limit_side_len = v;
    }
    if let Some(v) = ec.score_threshold {
        spec.box_thresh = v;
    }
}

/// Overlay `ec`'s recognition knobs onto the manifest's spec.
///
/// `batch_size` caps the batch bucket table and `enable_batch = false` pins it
/// to 1, so the sweep's axes keep their meaning against a bucketed engine.
#[cfg(feature = "mnn")]
fn apply_rec_config(spec: &mut gr_ocr_engine::RecSpec, ec: &EngineConfig) {
    if let Some(v) = ec.target_height {
        spec.height = v;
    }
    let cap = match (ec.enable_batch, ec.batch_size) {
        (Some(false), _) => Some(1),
        (_, Some(n)) => Some(n.max(1)),
        _ => None,
    };
    if let Some(cap) = cap {
        spec.batch_buckets.retain(|b| *b <= cap);
        if spec.batch_buckets.is_empty() {
            spec.batch_buckets = vec![cap];
        }
    }
}

/// Validate an `EngineConfig` — refuses obviously-broken values that would
/// panic inside `ocr-rs` if passed through.
pub fn validate(cfg: &EngineConfig) -> Result<(), String> {
    if let Some(v) = cfg.thread_count {
        if v == 0 {
            return Err("thread_count must be ≥ 1".into());
        }
    }
    if let Some(v) = cfg.max_side_len {
        if !(32..=4096).contains(&v) {
            return Err(format!("max_side_len {v} out of range [32, 4096]"));
        }
    }
    if let Some(v) = cfg.score_threshold {
        if !(0.0..=1.0).contains(&v) {
            return Err(format!("score_threshold {v} out of range [0.0, 1.0]"));
        }
    }
    if let Some(v) = cfg.batch_size {
        if v == 0 {
            return Err("batch_size must be ≥ 1".into());
        }
    }
    if let Some(v) = cfg.target_height {
        if !(8..=256).contains(&v) {
            return Err(format!("target_height {v} out of range [8, 256]"));
        }
    }
    Ok(())
}

/// Join recognised lines into a single string, sorted by reading order,
/// used as the recognizer's reading for CER.
///
/// Separated by a space, not a newline, for two independent reasons: it is what
/// production's `line_filter::join_lines` emits, and it is how the `*.txt`
/// ground-truth sidecars are written (one line, space-joined). Joining with
/// `'\n'` cost one substitution per line break against every sidecar, which put
/// a floor of ~0.012 under this corpus's CER — the metric could never read zero
/// and silently absorbed real regressions of the same size.
#[cfg(feature = "mnn")]
fn join_recognized(lines: &[crate::OcrTextLine]) -> String {
    let mut sorted: Vec<crate::OcrTextLine> = lines.to_vec();
    crate::sort_reading_order(&mut sorted);
    crate::line_filter::join_lines(&sorted, |l| l.text.as_str())
}

/// Compute the character error rate and similarity ratio between the
/// recognizer's raw output and the ground truth.
#[cfg(feature = "mnn")]
fn accuracy_metrics(joined: &str, ground_truth: &str) -> (f64, f64) {
    if ground_truth.is_empty() {
        return (0.0, 1.0);
    }
    let joined_chars: Vec<char> = joined.chars().collect();
    let gt_chars: Vec<char> = ground_truth.chars().collect();
    let weights = LevenshteinWeightTable::new(1, 1, 1);
    let distance =
        rf_levenshtein::levenshtein_distance(&joined_chars, &gt_chars, weights, usize::MAX);
    let cer = distance as f64 / gt_chars.len() as f64;
    let sim = rf_ratio::ratio(&joined_chars, &gt_chars) / 100.0;
    (cer, sim)
}

/// Load a `tweaks`-style image set: every `*.png` in `dir`, with a
/// sibling `*.txt` for ground truth. If a `preset.json` is present, it
/// is used to crop and preprocess the image so the prepared input matches
/// what the live session would feed the engine.
pub fn load_dataset(dir: &Path) -> Result<Vec<BenchImage>, String> {
    let mut images = Vec::new();
    let preset_path = dir.join("preset.json");
    let preset = if preset_path.exists() {
        let bytes = fs::read(&preset_path).map_err(|e| format!("read preset.json: {e}"))?;
        let parsed: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("parse preset.json: {e}"))?;
        let rois = parsed
            .get("rois")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "preset.json has no `rois` array".to_string())?;
        let first = rois
            .first()
            .ok_or_else(|| "preset.json has no ROIs".to_string())?;
        let roi: RoiPreset =
            serde_json::from_value(first.clone()).map_err(|e| format!("parse first ROI: {e}"))?;
        Some(roi)
    } else {
        None
    };

    for entry in fs::read_dir(dir).map_err(|e| format!("read dir: {e}"))? {
        let entry = entry.map_err(|e| format!("entry: {e}"))?;
        let path = entry.path();
        if !path.is_file() || path.extension().is_none_or(|e| e != "png") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_owned();
        let img = image::open(&path).map_err(|e| format!("load {}: {e}", path.display()))?;
        let gt_path = path.with_extension("txt");
        let ground_truth = if gt_path.exists() {
            Some(
                fs::read_to_string(&gt_path)
                    .map_err(|e| format!("read {}: {e}", gt_path.display()))?
                    .trim()
                    .to_owned(),
            )
        } else {
            None
        };
        let prepared = if let Some(roi) = &preset {
            apply_preset(&img, roi)?
        } else {
            img
        };
        images.push(BenchImage {
            name,
            source_path: path,
            prepared,
            ground_truth,
        });
    }
    images.sort_by(|a, b| a.name.cmp(&b.name));
    if images.is_empty() {
        return Err(format!("no PNGs found in {}", dir.display()));
    }
    Ok(images)
}

/// Apply a voice-pack preset's ROI + preprocessing to a single image.
fn apply_preset(img: &DynamicImage, roi: &RoiPreset) -> Result<DynamicImage, String> {
    let pixels = roi.spec().to_pixels(img.width(), img.height());
    if pixels.width == 0 || pixels.height == 0 {
        return Err("ROI region is zero-sized".into());
    }
    let x = pixels.x.max(0) as u32;
    let y = pixels.y.max(0) as u32;
    let crop = img.crop_imm(x, y, pixels.width, pixels.height);
    let pipeline = crate::PreprocessPipeline::from_steps(&roi.preprocessing);
    pipeline
        .process(crop)
        .map_err(|e| format!("preprocessing: {e}"))
}

/// Only `thread_count` requires recreating the MNN engine (it's baked into
/// `InferenceConfig` at `DetModel`/`RecModel` construction). Every other
/// knob — `max_side_len`, `score_threshold`, `batch_size`, `enable_batch`,
/// `target_height` — lives in `DetOptions`/`RecOptions`, which `ocr-rs`
/// reads fresh on every `detect`/`recognize` call and which `MnnDetector`/
/// `MnnRecognizer::set_options` can swap in place with no engine rebuild
/// (see their doc comments). So the sweep only ever reloads on a
/// `thread_count` change — a handful of times for a whole grid — and
/// applies every other knob via a near-free in-place update.
#[cfg(feature = "mnn")]
fn thread_count_of(ec: &EngineConfig) -> u32 {
    ec.thread_count.unwrap_or(4)
}

#[cfg(feature = "mnn")]
fn error_result(ec: &EngineConfig, message: String) -> BenchResult {
    BenchResult {
        config: ec.clone(),
        per_image: Vec::new(),
        grand_mean_total_ms: 0.0,
        grand_p95_total_ms: 0.0,
        grand_peak_rss_mb: 0.0,
        grand_mean_cer: None,
        error: Some(message),
    }
}

/// One config's outcome, reported as soon as it's available so callers can
/// stream progress instead of waiting for the whole sweep to finish (a
/// full/quick grid can run for minutes with no other signal of life).
#[cfg(feature = "mnn")]
#[derive(Debug)]
pub struct SweepStep<'a> {
    pub index: usize,
    pub total: usize,
    pub result: &'a BenchResult,
    pub config_elapsed: std::time::Duration,
    pub sweep_elapsed: std::time::Duration,
    /// Whether this step reloaded the MNN engines (only happens when
    /// `thread_count` differs from the previously loaded config — see
    /// `thread_count_of`). Most steps in a grid sweep are `false`.
    pub reloaded: bool,
}

/// Run the full sweep. Returns one [`BenchResult`] per engine config. The
/// runner is intentionally not async — it does no I/O other than file
/// reads and the speech of `MnnDetector::load_with_options`; spawners
/// wrap it in `spawn_blocking` (Tauri) or run it inline (CLI).
#[cfg(feature = "mnn")]
pub fn run_sweep(cfg: BenchConfig) -> Vec<BenchResult> {
    run_sweep_with_progress(cfg, |_| {})
}

/// Same as [`run_sweep`], but `on_step` fires after every config (pass or
/// fail) with enough detail to print a progress line — index/total,
/// per-config + running elapsed, and whether either model actually
/// reloaded (most configs in a full/quick grid reuse at least one, since
/// consecutive configs are grouped by which knobs they vary).
#[cfg(feature = "mnn")]
pub fn run_sweep_with_progress(
    cfg: BenchConfig,
    mut on_step: impl FnMut(&SweepStep),
) -> Vec<BenchResult> {
    let total = cfg.configs.len();
    let mut out = Vec::with_capacity(total);
    let sweep_start = Instant::now();
    let mut loaded: Option<LoadedEngine> = None;

    for (index, ec) in cfg.configs.iter().enumerate() {
        let step_start = Instant::now();
        let (result, reloaded) = match validate(ec) {
            Err(e) => (error_result(ec, e), false),
            Ok(()) => run_one_cached(&cfg, ec, &mut loaded),
        };
        on_step(&SweepStep {
            index,
            total,
            result: &result,
            config_elapsed: step_start.elapsed(),
            sweep_elapsed: sweep_start.elapsed(),
            reloaded,
        });
        out.push(result);
    }
    out
}

/// Load (or reuse + cheaply reconfigure) the detector/recognizer for `ec`
/// and run its iterations. Reload only happens on a `thread_count` change
/// (see [`thread_count_of`]); every other knob is applied in place via
/// `set_options` regardless of grid ordering.
#[cfg(feature = "mnn")]
/// A loaded detector/recognizer pair plus the pristine specs they were loaded
/// with.
///
/// The base specs are the point: each config's knobs are overlaid onto the
/// manifest's values, never onto the previous config's. Reading the current
/// spec back off a reused model instead would let overrides accumulate down the
/// sweep, so a config with `max_side_len: None` would silently inherit whatever
/// the config before it set.
#[cfg(feature = "mnn")]
pub(crate) struct LoadedEngine {
    thread_count: u32,
    detector: GrDetector,
    recognizer: GrRecognizer,
    det_base: gr_ocr_engine::DetSpec,
    rec_base: gr_ocr_engine::RecSpec,
}

#[cfg(feature = "mnn")]
fn run_one_cached(
    cfg: &BenchConfig,
    ec: &EngineConfig,
    loaded: &mut Option<LoadedEngine>,
) -> (BenchResult, bool) {
    let thread_count = thread_count_of(ec);
    let reloaded = loaded
        .as_ref()
        .is_none_or(|l| l.thread_count != thread_count);

    if reloaded {
        let options = engine_options_for(ec);
        let detector = match GrDetector::load_with_options(&cfg.models_dir, options) {
            Ok(d) => d,
            Err(e) => return (error_result(ec, format!("detector load: {e}")), true),
        };
        let recognizer = match GrRecognizer::load_with_options(&cfg.models_dir, options) {
            Ok(r) => r,
            Err(e) => return (error_result(ec, format!("recognizer load: {e}")), true),
        };
        let det_base = detector.spec();
        let rec_base = recognizer.spec();
        *loaded = Some(LoadedEngine {
            thread_count,
            detector,
            recognizer,
            det_base,
            rec_base,
        });
    }

    let engine = loaded.as_ref().expect("just loaded or reused");

    let mut det_spec = engine.det_base.clone();
    apply_det_config(&mut det_spec, ec);
    engine.detector.set_spec(det_spec);

    let mut rec_spec = engine.rec_base.clone();
    apply_rec_config(&mut rec_spec, ec);
    engine.recognizer.set_spec(rec_spec);

    let result = run_iterations(cfg, ec, &engine.detector, &engine.recognizer);
    (result, reloaded)
}

#[cfg(feature = "mnn")]
fn run_iterations(
    cfg: &BenchConfig,
    ec: &EngineConfig,
    detector: &GrDetector,
    recognizer: &GrRecognizer,
) -> BenchResult {
    let mut sys = sysinfo::System::new();
    let pid = sysinfo::get_current_pid().expect("pid");
    let mut per_image = Vec::with_capacity(cfg.images.len());
    for img in &cfg.images {
        // Warmup.
        for _ in 0..cfg.warmup {
            let _ = detect_and_recognize(detector, recognizer, &img.prepared);
        }
        let mut iters = Vec::with_capacity(cfg.iterations);
        for _ in 0..cfg.iterations {
            let r0 = detect_and_recognize(detector, recognizer, &img.prepared);
            let (cer, sim) = match (&r0.recognized, &img.ground_truth) {
                (Some(lines), Some(gt)) => {
                    let joined = join_recognized(lines);
                    let (c, s) = accuracy_metrics(&joined, gt);
                    (Some(c), Some(s))
                }
                _ => (None, None),
            };
            iters.push(BenchIteration {
                total_ms: r0.total_ms,
                det_ms: r0.det_ms,
                rec_ms: r0.rec_ms,
                // Filled in below, once per image — see the comment there.
                cpu_pct: 0.0,
                rss_mb: 0.0,
                virtual_mb: 0.0,
                detected_lines: r0.detected_lines,
                cer,
                similarity: sim,
            });
        }

        // One process snapshot per image rather than two per iteration.
        // `sysinfo` has no per-PID-only query on Windows — even filtered to
        // one PID, `refresh_processes` walks every process and thread on the
        // machine via `NtQuerySystemInformation` — so at 20 iterations ×
        // 2 samples that was 40+ full-system snapshots per config, dwarfing
        // both model load and the actual OCR calls. Safe to collapse: MNN's
        // buffer allocator caches memory for the largest input shape seen and
        // never shrinks it, so RSS only grows across a config's run — the
        // post-loop reading already *is* the peak, the per-iteration samples
        // were redundant, not more accurate.
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let proc = sys.process(pid);
        let rss_mb = proc
            .map(|p| p.memory() as f64 / (1024.0 * 1024.0))
            .unwrap_or(0.0);
        let virtual_mb = proc
            .map(|p| p.virtual_memory() as f64 / (1024.0 * 1024.0))
            .unwrap_or(0.0);
        let cpu_pct = proc.map(|p| p.cpu_usage()).unwrap_or(0.0);
        for it in &mut iters {
            it.rss_mb = rss_mb;
            it.virtual_mb = virtual_mb;
            it.cpu_pct = cpu_pct;
        }

        per_image.push(aggregate_image(&img.name, &iters));
    }

    let (
        mean_total,
        p95_total,
        _mean_det,
        _mean_rec,
        _mean_cpu,
        peak_rss,
        _peak_virt,
        mean_cer,
        _mean_sim,
    ) = aggregate_stats(&per_image);
    BenchResult {
        config: ec.clone(),
        per_image,
        grand_mean_total_ms: mean_total,
        grand_p95_total_ms: p95_total,
        grand_peak_rss_mb: peak_rss,
        grand_mean_cer: mean_cer,
        error: None,
    }
}

#[cfg(feature = "mnn")]
struct IterResult {
    total_ms: f64,
    det_ms: f64,
    rec_ms: f64,
    detected_lines: u32,
    recognized: Option<Vec<crate::OcrTextLine>>,
}

#[cfg(feature = "mnn")]
fn detect_and_recognize(
    detector: &GrDetector,
    recognizer: &GrRecognizer,
    img: &DynamicImage,
) -> IterResult {
    use crate::engine::{TextDetector, TextRecognizer};
    let det_start = Instant::now();
    let crops = match detector.detect(img) {
        Ok(c) => c,
        Err(_) => {
            return IterResult {
                total_ms: 0.0,
                det_ms: 0.0,
                rec_ms: 0.0,
                detected_lines: 0,
                recognized: None,
            };
        }
    };
    let det_ms = det_start.elapsed().as_secs_f64() * 1_000.0;
    if crops.is_empty() {
        return IterResult {
            total_ms: det_ms,
            det_ms,
            rec_ms: 0.0,
            detected_lines: 0,
            recognized: None,
        };
    }
    let crop_refs: Vec<&DynamicImage> = crops.iter().map(|c| &c.image).collect();
    let rec_start = Instant::now();
    let texts = recognizer.recognize(&crop_refs).unwrap_or_default();
    let rec_ms = rec_start.elapsed().as_secs_f64() * 1_000.0;
    let total_ms = det_ms + rec_ms;
    let recognized = crate::engine::join_crops(&crops, texts);
    IterResult {
        total_ms,
        det_ms,
        rec_ms,
        detected_lines: recognized.len() as u32,
        recognized: Some(recognized),
    }
}

#[cfg(feature = "mnn")]
fn aggregate_image(name: &str, iters: &[BenchIteration]) -> ImageBenchResult {
    if iters.is_empty() {
        return ImageBenchResult {
            image: name.to_owned(),
            iterations: Vec::new(),
            mean_total_ms: 0.0,
            p95_total_ms: 0.0,
            mean_det_ms: 0.0,
            mean_rec_ms: 0.0,
            mean_cpu_pct: 0.0,
            peak_rss_mb: 0.0,
            peak_virtual_mb: 0.0,
            mean_cer: None,
            mean_similarity: None,
        };
    }
    let n = iters.len() as f64;
    let mut totals: Vec<f64> = iters.iter().map(|i| i.total_ms).collect();
    totals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95_idx = ((totals.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
    let p95_total_ms = totals[p95_idx.min(totals.len() - 1)];
    let mean_total_ms = iters.iter().map(|i| i.total_ms).sum::<f64>() / n;
    let mean_det_ms = iters.iter().map(|i| i.det_ms).sum::<f64>() / n;
    let mean_rec_ms = iters.iter().map(|i| i.rec_ms).sum::<f64>() / n;
    let mean_cpu_pct = iters.iter().map(|i| i.cpu_pct).sum::<f32>() / iters.len() as f32;
    let peak_rss_mb = iters.iter().map(|i| i.rss_mb).fold(0.0f64, f64::max);
    let peak_virtual_mb = iters.iter().map(|i| i.virtual_mb).fold(0.0f64, f64::max);
    let cer_vals: Vec<f64> = iters.iter().filter_map(|i| i.cer).collect();
    let mean_cer = if cer_vals.is_empty() {
        None
    } else {
        Some(cer_vals.iter().sum::<f64>() / cer_vals.len() as f64)
    };
    let sim_vals: Vec<f64> = iters.iter().filter_map(|i| i.similarity).collect();
    let mean_similarity = if sim_vals.is_empty() {
        None
    } else {
        Some(sim_vals.iter().sum::<f64>() / sim_vals.len() as f64)
    };
    ImageBenchResult {
        image: name.to_owned(),
        iterations: iters.to_vec(),
        mean_total_ms,
        p95_total_ms,
        mean_det_ms,
        mean_rec_ms,
        mean_cpu_pct,
        peak_rss_mb,
        peak_virtual_mb,
        mean_cer,
        mean_similarity,
    }
}

#[cfg(feature = "mnn")]
fn aggregate_stats(
    rows: &[ImageBenchResult],
) -> (f64, f64, f64, f64, f32, f64, f64, Option<f64>, Option<f64>) {
    if rows.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, None, None);
    }
    let n = rows.len() as f64;
    let mean_total = rows.iter().map(|r| r.mean_total_ms).sum::<f64>() / n;
    let mut all_totals: Vec<f64> = rows
        .iter()
        .flat_map(|r| r.iterations.iter().map(|i| i.total_ms).collect::<Vec<_>>())
        .collect();
    all_totals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95_total = if all_totals.is_empty() {
        0.0
    } else {
        let idx = ((all_totals.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
        all_totals[idx.min(all_totals.len() - 1)]
    };
    let mean_det = rows.iter().map(|r| r.mean_det_ms).sum::<f64>() / n;
    let mean_rec = rows.iter().map(|r| r.mean_rec_ms).sum::<f64>() / n;
    let mean_cpu = rows.iter().map(|r| r.mean_cpu_pct).sum::<f32>() / rows.len() as f32;
    let peak_rss = rows.iter().map(|r| r.peak_rss_mb).fold(0.0f64, f64::max);
    let peak_virt = rows
        .iter()
        .map(|r| r.peak_virtual_mb)
        .fold(0.0f64, f64::max);
    let cer_vals: Vec<f64> = rows.iter().filter_map(|r| r.mean_cer).collect();
    let mean_cer = if cer_vals.is_empty() {
        None
    } else {
        Some(cer_vals.iter().sum::<f64>() / cer_vals.len() as f64)
    };
    let sim_vals: Vec<f64> = rows.iter().filter_map(|r| r.mean_similarity).collect();
    let mean_sim = if sim_vals.is_empty() {
        None
    } else {
        Some(sim_vals.iter().sum::<f64>() / sim_vals.len() as f64)
    };
    (
        mean_total, p95_total, mean_det, mean_rec, mean_cpu, peak_rss, peak_virt, mean_cer,
        mean_sim,
    )
}

#[cfg(feature = "mnn")]
use crate::engine::{GrDetector, GrRecognizer};

/// Write the per-iteration CSV report at `path`.
pub fn write_csv(summary: &BenchSummary, path: &Path) -> Result<(), String> {
    use std::io::Write;
    let mut f = fs::File::create(path).map_err(|e| format!("create: {e}"))?;
    writeln!(
        f,
        "combo,image,iter,total_ms,det_ms,rec_ms,cpu_pct,rss_mb,virtual_mb,detected_lines,cer,similarity"
    )
    .map_err(|e| format!("write: {e}"))?;
    for c in &summary.configs {
        for img in &c.per_image {
            for (i, it) in img.iterations.iter().enumerate() {
                let cer = it
                    .cer
                    .map(|v| format!("{v:.4}"))
                    .unwrap_or_else(|| "N/A".into());
                let sim = it
                    .similarity
                    .map(|v| format!("{v:.4}"))
                    .unwrap_or_else(|| "N/A".into());
                writeln!(
                    f,
                    "{},{},{},{:.4},{:.4},{:.4},{:.2},{:.4},{:.4},{},{},{}",
                    csv_escape(&c.config.name),
                    csv_escape(&img.image),
                    i,
                    it.total_ms,
                    it.det_ms,
                    it.rec_ms,
                    it.cpu_pct,
                    it.rss_mb,
                    it.virtual_mb,
                    it.detected_lines,
                    cer,
                    sim
                )
                .map_err(|e| format!("write: {e}"))?;
            }
        }
    }
    Ok(())
}

/// Write the Markdown summary report at `path`.
pub fn write_markdown(summary: &BenchSummary, path: &Path) -> Result<(), String> {
    use std::io::Write;
    let mut f = fs::File::create(path).map_err(|e| format!("create: {e}"))?;
    let rows = summary.aggregated();
    f.write_all(b"# OCR Benchmark Run\n\n")
        .map_err(|e| format!("write: {e}"))?;
    f.write_all(
        format!(
            "Started: `{}`\nFinished: `{}`\n\n",
            summary.started_at, summary.finished_at
        )
        .as_bytes(),
    )
    .map_err(|e| format!("write: {e}"))?;
    if !summary.images.is_empty() {
        f.write_all(b"## Images\n\n")
            .map_err(|e| format!("write: {e}"))?;
        writeln!(f, "- {} image(s)\n", summary.images.len()).map_err(|e| format!("write: {e}"))?;
        for img in &summary.images {
            writeln!(
                f,
                "  - `{}` ({}x{}){}\n",
                img.name,
                img.prepared_size[0],
                img.prepared_size[1],
                if img.has_ground_truth {
                    " (ground-truth available)"
                } else {
                    ""
                }
            )
            .map_err(|e| format!("write: {e}"))?;
        }
    }
    f.write_all(b"\n## Summary (sorted by mean_total_ms ascending)\n\n")
        .map_err(|e| format!("write: {e}"))?;
    f.write_all(
        b"| combo | change | mean_total_ms | p95_total_ms | peak_rss_mb | mean_cer | speedup_vs_baseline | rss_delta_mb | cer_delta |\n"
    )
    .map_err(|e| format!("write: {e}"))?;
    f.write_all("|---|---|---:|---:|---:|---:|---:|---:|---:|\n".as_bytes())
        .map_err(|e| format!("write: {e}"))?;
    for r in &rows {
        let cer = r
            .mean_cer
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "N/A".into());
        let speedup = r
            .speedup_vs_baseline
            .map(|v| format!("{v:.2}x"))
            .unwrap_or_else(|| "-".into());
        let rss_d = r
            .rss_delta_vs_baseline_mb
            .map(|v| format!("{v:+.1}"))
            .unwrap_or_else(|| "-".into());
        let cer_d = match r.cer_delta_vs_baseline {
            Some(v) => format!("{v:+.3}"),
            None => "-".to_owned(),
        };
        writeln!(
            f,
            "| `{}` | {} | {:.2} | {:.2} | {:.1} | {} | {} | {} | {} |",
            r.name,
            r.change,
            r.mean_total_ms,
            r.p95_total_ms,
            r.peak_rss_mb,
            cer,
            speedup,
            rss_d,
            cer_d,
        )
        .map_err(|e| format!("write: {e}"))?;
    }
    if summary.configs.iter().any(|c| c.error.is_some()) {
        f.write_all(b"\n## Errors\n\n")
            .map_err(|e| format!("write: {e}"))?;
        for c in &summary.configs {
            if let Some(e) = &c.error {
                writeln!(f, "- `{}`: {}\n", c.config.name, e).map_err(|e| format!("write: {e}"))?;
            }
        }
    }
    Ok(())
}

/// Write the structured run as JSON so downstream tools (scripts,
/// spreadsheets, dashboards) can ingest it without re-parsing the CSV.
/// Includes every `AggregatedRow` + the per-iteration `BenchIteration`s.
pub fn write_json(summary: &BenchSummary, path: &Path) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(summary).map_err(|e| format!("serialize JSON: {e}"))?;
    fs::write(path, bytes).map_err(|e| format!("write: {e}"))?;
    Ok(())
}

/// Convenience: derive a sensible default baseline name (`"baseline"`)
/// or the first config if none was tagged.
#[must_use]
pub fn default_baseline(summary: &BenchSummary) -> Option<String> {
    if let Some(name) = &summary.baseline {
        return Some(name.clone());
    }
    summary.configs.first().map(|c| c.config.name.clone())
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        let escaped = s.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        s.to_owned()
    }
}

/// Build a complete `BenchSummary` from raw `BenchResult`s and image
/// metadata. Useful for the Tauri command, which already has the inputs.
#[allow(clippy::missing_const_for_fn)]
pub fn build_summary(
    configs: Vec<BenchResult>,
    images: &[BenchImage],
    started_at: String,
    finished_at: String,
    models_dir: Option<PathBuf>,
) -> BenchSummary {
    let images_meta = images
        .iter()
        .map(|i| BenchImageMeta {
            name: i.name.clone(),
            source_path: i.source_path.display().to_string(),
            prepared_size: [i.prepared.width(), i.prepared.height()],
            has_ground_truth: i.ground_truth.is_some(),
        })
        .collect();
    BenchSummary {
        configs,
        baseline: Some("baseline".to_owned()),
        started_at,
        finished_at,
        images: images_meta,
        models_dir: models_dir.map(|p| p.display().to_string()),
    }
}
