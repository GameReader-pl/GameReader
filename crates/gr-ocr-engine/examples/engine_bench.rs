//! Latency and memory for the PP-OCRv6 engine, on the same frames and in the
//! same units as `gr-ocr`'s existing `ocr_bench` — so the numbers are directly
//! comparable to the `ocr-rs` baseline they are meant to beat.
//!
//! ```text
//! cargo run --release -p gr-ocr-engine --features mnn --example engine_bench
//! cargo run --release -p gr-ocr-engine --features mnn --example engine_bench -- --threads 8 --precision low
//! cargo run --release -p gr-ocr-engine --features mnn --example engine_bench -- --datasets tweaks/gta3de,tweaks/gta3de-720p
//! cargo run --release -p gr-ocr-engine --features mnn --example engine_bench -- --models target/ocr-latin-exp/models
//! ```
//!
//! `--precision` selects MNN's arithmetic mode. The *storage* precision is not
//! selectable here: a models directory is always exactly `det.mnn` + `rec.mnn` +
//! `keys.txt` (see [`gr_ocr_engine::DET_FILE`]), so whichever precision
//! `bin/convert-ocr-models.ps1` shipped is what loads. To compare storage
//! precisions, convert into two directories and run the binary twice —
//! interleaved, per the note on latency noise in `AGENTS.md`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use gr_ocr_engine::{MemoryMode, ModelManifest, OcrEngine, PowerMode, Precision, RuntimeConfig};
use image::DynamicImage;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

struct Args {
    precision: Precision,
    threads: u32,
    iterations: usize,
    warmup: usize,
    limit_side_len: Option<u32>,
    /// Detection score floor. The only gate on a box's score, so this is the
    /// knob to sweep when text is being missed rather than misread.
    box_thresh: Option<f32>,
    /// Pixel-level binarization threshold, below `box_thresh` in the pipeline:
    /// a glyph whose pixels never reach it never forms a component at all.
    thresh: Option<f32>,
    max_width: Option<u32>,
    max_batch: Option<u32>,
    kpi: Option<KpiMode>,
    /// Corpus directories under the repo root, comma-separated. Each holds
    /// `<n>.png` frames with `<n>.txt` ground-truth sidecars and a
    /// `preset.json` naming the ROI.
    datasets: Vec<String>,
    /// Models directory, relative to the repo root unless absolute. Defaults to
    /// `resources/ocr-models`. Two directories plus this flag are what make an
    /// interleaved A/B of model sets possible with one binary.
    models: Option<String>,
    /// Print every recognized line from the final timed iteration of each
    /// frame, so an A/B of two model sets can be diffed line by line without
    /// adding an inference to the measured loop.
    dump_lines: bool,
    /// Baseline path for --record/--check. Defaults to the committed
    /// `kpi/baseline.json`. Required when --record is used with --models, so an
    /// alternate model set cannot silently overwrite the shipped baseline.
    baseline: Option<String>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            precision: Precision::Normal,
            threads: 4,
            iterations: 20,
            warmup: 3,
            limit_side_len: None,
            box_thresh: None,
            thresh: None,
            max_width: None,
            max_batch: None,
            kpi: None,
            datasets: vec![DEFAULT_DATASET.to_string()],
            models: None,
            dump_lines: false,
            baseline: None,
        }
    }
}

/// The corpus the committed baseline was recorded on. Kept as the default so
/// `bun run kpi:ocr` needs no arguments.
const DEFAULT_DATASET: &str = "tweaks/gta3de";

/// Character error rate against the ground-truth sidecar, normalized by its
/// length — the same metric `gr-ocr`'s `ocr_bench` reports.
fn cer(truth: &str, got: &str) -> f64 {
    let a: Vec<char> = truth.chars().collect();
    let b: Vec<char> = got.chars().collect();
    if a.is_empty() {
        return if b.is_empty() { 0.0 } else { 1.0 };
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0_usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()] as f64 / a.len() as f64
}

/// Joins recognized lines in reading order, top to bottom then left to right.
fn joined(lines: &[gr_ocr_engine::OcrLine]) -> String {
    let mut ordered = lines.to_vec();
    ordered.sort_by(|a, b| {
        a.bbox[1]
            .partial_cmp(&b.bbox[1])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.bbox[0]
                    .partial_cmp(&b.bbox[0])
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    ordered
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut argv = std::env::args().skip(1);
    while let Some(flag) = argv.next() {
        let mut value = || argv.next().unwrap_or_default();
        match flag.as_str() {
            "--threads" => args.threads = value().parse().unwrap_or(args.threads),
            "--iter" => args.iterations = value().parse().unwrap_or(args.iterations),
            "--warmup" => args.warmup = value().parse().unwrap_or(args.warmup),
            "--limit" => args.limit_side_len = value().parse().ok(),
            "--box-thresh" => args.box_thresh = value().parse().ok(),
            "--thresh" => args.thresh = value().parse().ok(),
            "--max-width" => args.max_width = value().parse().ok(),
            "--max-batch" => args.max_batch = value().parse().ok(),
            "--datasets" => {
                args.datasets = value()
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "--models" => args.models = Some(value()),
            "--dump-lines" => args.dump_lines = true,
            "--baseline" => args.baseline = Some(value()),
            "--precision" => {
                args.precision = match value().as_str() {
                    "low" | "fp16" => Precision::Low,
                    "high" | "fp32" => Precision::High,
                    _ => Precision::Normal,
                }
            }
            "--check" => args.kpi = Some(KpiMode::Check),
            "--record" => args.kpi = Some(KpiMode::Record),
            other => eprintln!("ignoring unknown flag {other}"),
        }
    }
    args
}

/// What to do with `kpi/baseline.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KpiMode {
    /// Fail the process if the run has regressed past tolerance.
    Check,
    /// Overwrite the baseline with this run.
    Record,
}

/// A committed performance baseline.
///
/// The machine fingerprint is load-bearing: latency and RSS are properties of
/// the box as much as the code, so on a different CPU those two are reported but
/// not enforced. CER is deterministic and is always enforced.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Baseline {
    cpu: String,
    physical_cores: usize,
    det_model: String,
    rec_model: String,
    /// Model-set directory relative to the repo root. `det.mnn` and `rec.mnn`
    /// are generic names, so this is what distinguishes the Latin and full
    /// sets in a committed baseline. Defaulted for older baselines.
    #[serde(default)]
    models_dir: String,
    /// Recogniser CTC label count. The models directory plus this identifies
    /// the set even when both use the same filenames. Defaulted for older
    /// baselines.
    #[serde(default)]
    label_count: usize,
    threads: u32,
    limit_side_len: u32,
    /// Which frames the numbers below were measured on. CER across different
    /// corpora is not comparable, so a mismatch fails the gate rather than
    /// reporting a meaningless delta. Defaulted so an older baseline still
    /// deserializes — it then reads as "unknown corpus" and fails loudly.
    #[serde(default)]
    corpus: String,
    mean_ms: f64,
    p95_ms: f64,
    peak_rss_mb: f64,
    cer: f64,
}

/// Regression tolerances. Latency gets the loosest band because it is the
/// noisiest signal even on a fixed machine.
const LATENCY_TOLERANCE: f64 = 0.07;
const RSS_TOLERANCE: f64 = 0.05;
const CER_TOLERANCE: f64 = 0.005;

fn baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("kpi/baseline.json")
}

fn resolved_baseline_path(explicit: Option<&str>) -> PathBuf {
    match explicit {
        Some(path) => repo_root().join(path),
        None => baseline_path(),
    }
}

fn fingerprint(system: &mut System) -> (String, usize) {
    system.refresh_cpu_all();
    let cpu = system
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    (cpu, System::physical_core_count().unwrap_or(0))
}

/// Compares `current` against the committed baseline. Returns true when the run
/// is acceptable.
fn kpi_check(current: &Baseline, path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!(
            "\nno baseline at {} — run with --record first",
            path.display()
        );
        return false;
    };
    let base: Baseline = match serde_json::from_str(&text) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("\nbaseline at {} is unreadable: {e}", path.display());
            return false;
        }
    };

    println!("\n=== KPI check against {} ===", path.display());
    let mut ok = true;

    // Corpus first: every number below is measured on it, so a mismatch makes
    // the whole comparison meaningless rather than merely noisy. Fail rather
    // than warn — a silently-invalid CER gate is how the geometry regressions
    // this crate shipped went unnoticed.
    if current.corpus != base.corpus {
        println!("  FAIL  corpus differs from the baseline");
        println!("        baseline: {}", base.corpus);
        println!("        this run: {}", current.corpus);
        println!("        re-record with --record, or pass --datasets to match");
        return false;
    }

    // The weights and charset filenames are generic, so a different model set
    // must be rejected rather than compared. A deliberate model change is a
    // re-record, not a silent pass.
    if !base.models_dir.is_empty() && base.models_dir != current.models_dir {
        println!("  FAIL  model directory differs from the baseline");
        println!("        baseline: {}", base.models_dir);
        println!("        this run: {}", current.models_dir);
        println!("        re-record with --record, or pass --baseline with the matching set");
        return false;
    }
    if base.label_count != 0 && base.label_count != current.label_count {
        println!("  FAIL  recogniser label count differs from the baseline");
        println!(
            "        baseline: {}, this run: {}",
            base.label_count, current.label_count
        );
        return false;
    }

    // CER next: machine-independent, so it is enforced everywhere.
    let cer_budget = base.cer + CER_TOLERANCE;
    let cer_ok = current.cer <= cer_budget;
    println!(
        "  {} CER          {:.4} vs {:.4} (budget {:.4})",
        if cer_ok { "PASS" } else { "FAIL" },
        current.cer,
        base.cer,
        cer_budget
    );
    ok &= cer_ok;

    let same_machine = current.cpu == base.cpu && current.physical_cores == base.physical_cores;
    let same_config = current.det_model == base.det_model
        && current.rec_model == base.rec_model
        && current.threads == base.threads
        && current.limit_side_len == base.limit_side_len;

    if !same_config {
        println!(
            "  WARN  configuration differs from the baseline \
             (baseline: {} / {} / {} threads / limit {})",
            base.det_model, base.rec_model, base.threads, base.limit_side_len
        );
    }

    if !same_machine {
        println!(
            "  SKIP  latency and RSS: baseline was recorded on '{}' ({} cores), this is '{}' ({} cores)",
            base.cpu, base.physical_cores, current.cpu, current.physical_cores
        );
        println!(
            "        observed: mean {:.2} ms (baseline {:.2}), RSS {:.1} MB (baseline {:.1})",
            current.mean_ms, base.mean_ms, current.peak_rss_mb, base.peak_rss_mb
        );
        return ok;
    }

    for (label, value, reference, tolerance) in [
        (
            "mean latency",
            current.mean_ms,
            base.mean_ms,
            LATENCY_TOLERANCE,
        ),
        (
            "p95 latency ",
            current.p95_ms,
            base.p95_ms,
            LATENCY_TOLERANCE,
        ),
        (
            "peak RSS    ",
            current.peak_rss_mb,
            base.peak_rss_mb,
            RSS_TOLERANCE,
        ),
    ] {
        let budget = reference * (1.0 + tolerance);
        let passed = value <= budget;
        println!(
            "  {} {label} {value:.2} vs {reference:.2} (budget {budget:.2}, {:+.1}%)",
            if passed { "PASS" } else { "FAIL" },
            (value / reference - 1.0) * 100.0
        );
        ok &= passed;
    }
    ok
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ROI rect a dataset's `preset.json` names, as fractions of the frame.
///
/// Fractions rather than pixels is what lets one preset serve captures at
/// several resolutions — which is the whole point of the scaled corpora, since
/// glyph height is exactly the variable the detector's side-length budget acts
/// on.
#[derive(Clone, Copy)]
struct RoiRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// What a dataset's preset asks for before the frame reaches the engine.
///
/// Only the steps that change what the detector sees are modelled. `invert` is
/// not cosmetic: PP-OCR is trained on dark text over a light ground, so a preset
/// that inverts light-on-dark subtitles is handing the model a different image
/// entirely. Ignoring it here would measure an input production never feeds.
#[derive(Clone, Copy, Default)]
struct Preprocess {
    invert: bool,
}

/// Reads the first ROI rect out of a dataset's `preset.json`.
///
/// Deliberately a small hand-rolled scan rather than pulling `gr-ocr`'s
/// `RoiPreset` in: this example must keep building with `gr-ocr-engine` alone,
/// and a dev-dependency on the product crate would invert the layering the
/// crate is built around.
fn load_roi(preset: &Path) -> (RoiRect, Preprocess) {
    let text = std::fs::read_to_string(preset)
        .unwrap_or_else(|e| panic!("{} is readable: {e}", preset.display()));
    let field = |name: &str| -> f32 {
        let key = format!("\"{name}\"");
        let at = text.find(&key).unwrap_or_else(|| {
            panic!(
                "{} has no \"{name}\" in its first ROI rect",
                preset.display()
            )
        });
        let rest = &text[at + key.len()..];
        let start = rest.find(|c: char| c.is_ascii_digit() || c == '-' || c == '.');
        let rest = &rest[start.expect("a number follows the key")..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.' || c == 'e'))
            .unwrap_or(rest.len());
        rest[..end].parse().expect("ROI rect fields are numbers")
    };
    // `rect` is the first object holding these four keys, so scanning from the
    // top of the file finds it before any later geometry/reference block.
    let rect = RoiRect {
        x: field("x"),
        y: field("y"),
        width: field("width"),
        height: field("height"),
    };
    let pre = Preprocess {
        invert: text.contains("\"invert\""),
    };
    (rect, pre)
}

/// Cuts `roi` out of a frame and grayscales it — the same input the live
/// pipeline hands the engine, and the same one `ocr_bench` measures against.
fn subtitle_roi(path: &Path, roi: RoiRect, pre: Preprocess) -> DynamicImage {
    let img = image::open(path).unwrap_or_else(|e| panic!("{} decodes: {e}", path.display()));
    let (w, h) = (img.width() as f32, img.height() as f32);
    let crop = img.crop_imm(
        (roi.x * w) as u32,
        (roi.y * h) as u32,
        (roi.width * w) as u32,
        (roi.height * h) as u32,
    );
    let mut luma = crop.to_luma8();
    if pre.invert {
        for pixel in luma.pixels_mut() {
            pixel.0[0] = 255 - pixel.0[0];
        }
    }
    DynamicImage::ImageLuma8(luma)
}

/// One corpus frame: display name, the grayscaled ROI, and its ground truth.
struct Frame {
    name: String,
    image: DynamicImage,
    truth: String,
}

/// Loads every `<n>.png` / `<n>.txt` pair in each dataset directory.
///
/// Frames are named `<dataset>/<n>` so a multi-dataset run stays readable and
/// the corpus fingerprint below is stable regardless of directory order.
fn load_frames(root: &Path, datasets: &[String]) -> Vec<Frame> {
    let mut frames = Vec::new();
    for dataset in datasets {
        let dir = root.join(dataset);
        let (roi, pre) = load_roi(&dir.join("preset.json"));
        let mut pngs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{} is readable: {e}", dir.display()))
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "png"))
            .collect();
        pngs.sort();
        assert!(!pngs.is_empty(), "{} holds no frames", dir.display());
        for png in pngs {
            let stem = png
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("frame names are UTF-8")
                .to_string();
            let truth = std::fs::read_to_string(png.with_extension("txt"))
                .unwrap_or_else(|e| panic!("ground truth for {stem} in {dataset}: {e}"));
            frames.push(Frame {
                name: format!("{dataset}/{stem}"),
                image: subtitle_roi(&png, roi, pre),
                truth: truth.trim().to_string(),
            });
        }
    }
    frames
}

/// A stable identifier for the corpus a baseline was recorded on.
///
/// CER across different corpora is not comparable, so the KPI gate refuses to
/// compare runs whose fingerprints differ rather than silently reporting a
/// meaningless delta. Ground-truth length is included so editing a sidecar
/// invalidates the baseline too.
fn corpus_fingerprint(frames: &[Frame]) -> String {
    let mut parts: Vec<String> = frames
        .iter()
        .map(|f| format!("{}:{}", f.name, f.truth.chars().count()))
        .collect();
    parts.sort();
    parts.join(",")
}

fn rss_mb(system: &mut System, pid: Pid) -> f64 {
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system
        .process(pid)
        .map(|p| p.memory() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

fn main() {
    let args = parse_args();
    if args.datasets.is_empty() {
        eprintln!("--datasets must name at least one corpus directory");
        std::process::exit(1);
    }
    if args.iterations == 0 {
        eprintln!("--iter must be at least 1");
        std::process::exit(1);
    }
    if args.kpi == Some(KpiMode::Record) && args.models.is_some() && args.baseline.is_none() {
        eprintln!(
            "refusing to overwrite the shipped baseline from an alternate --models directory; \
             pass --baseline <path>"
        );
        std::process::exit(1);
    }
    let baseline_file = resolved_baseline_path(args.baseline.as_deref());

    let dir = match &args.models {
        Some(path) => repo_root().join(path),
        None => repo_root().join("resources/ocr-models"),
    };
    if !dir.join(gr_ocr_engine::DET_FILE).is_file() {
        eprintln!(
            "no models at {} — run bin/convert-ocr-models.ps1",
            dir.display()
        );
        std::process::exit(1);
    }

    let mut manifest = ModelManifest::for_dir(&dir).expect("built-in config is valid");
    if let Some(limit) = args.limit_side_len {
        manifest.det.limit_side_len = limit;
    }
    if let Some(box_thresh) = args.box_thresh {
        manifest.det.box_thresh = box_thresh;
    }
    if let Some(thresh) = args.thresh {
        manifest.det.thresh = thresh;
    }
    if let Some(max) = args.max_width {
        // Sets the top of the ladder in either direction. Truncating alone
        // could only ever make the aspect cap tighter, which meant the one knob
        // that governs how hard a long line is squashed could not be swept
        // upward at all — so the cap could never be shown to be the problem.
        manifest.rec.width_buckets.retain(|w| *w < max);
        manifest.rec.width_buckets.push(max);
    }
    if let Some(max) = args.max_batch {
        manifest.rec.batch_buckets.retain(|b| *b <= max);
        if manifest.rec.batch_buckets.is_empty() {
            manifest.rec.batch_buckets = vec![max];
        }
    }
    manifest.validate().unwrap_or_else(|e| {
        eprintln!("--max-width/--max-batch produced an invalid manifest: {e}");
        std::process::exit(1);
    });

    let config = RuntimeConfig::default()
        .with_threads(args.threads)
        .with_precision(args.precision)
        .with_memory(MemoryMode::Low)
        .with_power(PowerMode::High);
    let factory = gr_ocr_engine::MnnBackendFactory::new(config).expect("runtime builds");

    let mut system = System::new();
    let pid = Pid::from_u32(std::process::id());
    let rss_before = rss_mb(&mut system, pid);

    let load_start = Instant::now();
    let mut engine = OcrEngine::load(manifest, &factory).expect("engine loads");
    let load_ms = load_start.elapsed().as_secs_f64() * 1000.0;

    let frames = load_frames(&repo_root(), &args.datasets);
    let corpus = corpus_fingerprint(&frames);

    for _ in 0..args.warmup {
        for frame in &frames {
            engine.read(&frame.image).expect("reads");
        }
    }

    // Report what the engine is actually running, not what was typed: with no
    // flags the manifest supplies the weights and geometry, and printing the
    // flag defaults instead would mislabel every number below.
    // Copied out rather than borrowed: `engine.read` needs `&mut engine` below.
    let m = engine.manifest().clone();
    println!(
        "models={} det={} rec={} precision={:?} threads={} limit={} thresh={} box_thresh={} \
         widths={:?} batches={:?} iterations={}",
        dir.display(),
        gr_ocr_engine::DET_FILE,
        gr_ocr_engine::REC_FILE,
        args.precision,
        args.threads,
        m.det.limit_side_len,
        m.det.thresh,
        m.det.box_thresh,
        m.rec.width_buckets,
        m.rec.batch_buckets,
        args.iterations
    );
    println!("model load: {load_ms:.1} ms");
    println!("corpus: {}", args.datasets.join(", "));
    println!(
        "{:<22} {:>10} {:>10} {:>8} {:>8} {:>7}",
        "frame", "mean_ms", "p95_ms", "lines", "cer", "peak_mb"
    );

    let mut all_times = Vec::new();
    let mut all_cer = Vec::new();
    let mut peak_rss = rss_before;
    for frame in &frames {
        let mut times = Vec::with_capacity(args.iterations);
        let mut lines = 0;
        let mut text = String::new();
        let mut last_result = Vec::new();
        for _ in 0..args.iterations {
            let start = Instant::now();
            let result = engine.read(&frame.image).expect("reads");
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            lines = result.len();
            text = joined(&result);
            last_result = result;
        }
        peak_rss = peak_rss.max(rss_mb(&mut system, pid));
        let error = cer(&frame.truth, &text);
        all_cer.push(error);
        times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{:<22} {:>10.2} {:>10.2} {:>8} {:>8.4} {:>7.1}",
            frame.name,
            mean,
            percentile(&times, 0.95),
            lines,
            error,
            peak_rss
        );
        if error > 0.0 {
            println!("           expected: {}", frame.truth);
            println!("           got:      {text}");
        }
        if args.dump_lines {
            // The final timed iteration's result, not a fresh inference: an
            // extra read here would heat the CPU and allocate after the RSS
            // sample, changing the measurement it is supposed to describe.
            for (index, line) in last_result.iter().enumerate() {
                println!(
                    "line\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    frame.name,
                    index,
                    line.bbox[0],
                    line.bbox[1],
                    line.bbox[2],
                    line.bbox[3],
                    line.det_score,
                    line.confidence,
                    line.text
                );
            }
        }
        all_times.extend(times);
    }

    all_times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let grand_mean = all_times.iter().sum::<f64>() / all_times.len() as f64;
    let mean_cer = all_cer.iter().sum::<f64>() / all_cer.len() as f64;
    println!(
        "\ngrand mean {:.2} ms   p95 {:.2} ms   peak RSS {:.1} MB   CER {:.4} (baseline before load {:.1} MB)",
        grand_mean,
        percentile(&all_times, 0.95),
        peak_rss,
        mean_cer,
        rss_before
    );
    // The `ocr-rs` numbers were taken on `tweaks/gta3de` alone, so printing them
    // beside a run over any other corpus would invite a comparison that is not
    // one.
    if args.datasets == [DEFAULT_DATASET] {
        println!(
            "ocr-rs reference on the same frames: 54.26 ms mean / 61.32 p95 / 85.8 MB (production defaults),\n\
             best of 109 swept configs 40.22 ms / 44.54 p95 / 88.0 MB"
        );
    }

    let Some(mode) = args.kpi else { return };

    let (cpu, physical_cores) = fingerprint(&mut system);
    let current = Baseline {
        cpu,
        physical_cores,
        det_model: gr_ocr_engine::DET_FILE.to_string(),
        rec_model: gr_ocr_engine::REC_FILE.to_string(),
        models_dir: dir
            .strip_prefix(repo_root())
            .unwrap_or(dir.as_path())
            .to_string_lossy()
            .replace('\\', "/"),
        label_count: engine.recognizer().charset().len(),
        threads: args.threads,
        limit_side_len: m.det.limit_side_len,
        corpus,
        mean_ms: grand_mean,
        p95_ms: percentile(&all_times, 0.95),
        peak_rss_mb: peak_rss,
        cer: mean_cer,
    };

    match mode {
        KpiMode::Record => {
            if !current.mean_ms.is_finite()
                || !current.p95_ms.is_finite()
                || !current.peak_rss_mb.is_finite()
                || !current.cer.is_finite()
            {
                eprintln!(
                    "\nrefusing to record a non-finite baseline (mean_ms={}, p95_ms={}, \
                     peak_rss_mb={}, cer={}) — check --datasets and --iter",
                    current.mean_ms, current.p95_ms, current.peak_rss_mb, current.cer
                );
                std::process::exit(1);
            }
            if let Some(parent) = baseline_file.parent() {
                std::fs::create_dir_all(parent).expect("creates kpi dir");
            }
            let json = serde_json::to_string_pretty(&current).expect("serializes");
            std::fs::write(&baseline_file, format!("{json}\n")).expect("writes baseline");
            println!("\nrecorded baseline to {}", baseline_file.display());
        }
        KpiMode::Check => {
            if kpi_check(&current, &baseline_file) {
                println!("\nKPI OK");
            } else {
                eprintln!("\nKPI REGRESSION");
                std::process::exit(1);
            }
        }
    }
}
