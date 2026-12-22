//! OCR benchmark CLI — the primary benchmark runner. Sweeps every
//! combination of the engine settings (full grid by default), prints
//! progress + top performers + Pareto frontier + best-without-accuracy-loss
//! as it runs, and saves CSV / Markdown / JSON artifacts for later
//! analysis.
//!
//! Designed to be the main "rerun anytime and see how good it is" tool.
//! Run with:
//!
//! ```text
//! cargo run --release -p gr-ocr --example ocr_bench --features mnn -- \
//!     --images tweaks/gta3de/ \
//!     --datasets tweaks/gta3de/ tweaks/another-game/ \
//!     --mode full --iter 20 --warmup 3
//! ```
//!
//! `tweaks/gta3de/` is the default dataset if none is given. Models
//! resolved from `resources/ocr-models/` (same path the dev preview uses).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gr_ocr::{
    build_summary, default_baseline, load_datasets, run_sweep_with_progress, write_csv, write_json,
    write_markdown, BenchConfig, BenchSummary, EngineConfig, GridLevel, SweepStep,
};

fn main() {
    if let Err(e) = run(Args::parse()) {
        eprintln!("ocr_bench: {e}");
        std::process::exit(1);
    }
}

struct Args {
    datasets: Vec<PathBuf>,
    out_dir: PathBuf,
    models_dir: Option<PathBuf>,
    mode: GridLevel,
    iterations: usize,
    warmup: usize,
    custom: Option<String>,
    cer_tolerance: f64,
    print_top: usize,
    quiet: bool,
    baseline_name: Option<String>,
}

impl Args {
    fn parse() -> Self {
        let mut datasets: Vec<PathBuf> = Vec::new();
        let mut out_dir: Option<PathBuf> = None;
        let mut models_dir: Option<PathBuf> = None;
        let mut mode = GridLevel::Full;
        let mut iterations: usize = 20;
        let mut warmup: usize = 3;
        let mut custom: Option<String> = None;
        let mut cer_tolerance: f64 = 0.0;
        let mut print_top: usize = 10;
        let mut quiet = false;
        let mut baseline_name: Option<String> = None;

        let raw: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < raw.len() {
            let arg = raw[i].clone();
            match arg.as_str() {
                "--images" => {
                    if let Some(v) = raw.get(i + 1) {
                        datasets.push(PathBuf::from(v));
                        i += 2;
                    } else {
                        eprintln!("--images needs a value");
                        std::process::exit(2);
                    }
                }
                "--datasets" => {
                    if let Some(v) = raw.get(i + 1) {
                        for p in v.split(',') {
                            datasets.push(PathBuf::from(p));
                        }
                        i += 2;
                    } else {
                        eprintln!("--datasets needs a value (comma-separated)");
                        std::process::exit(2);
                    }
                }
                "--out" => {
                    out_dir = raw.get(i + 1).map(PathBuf::from);
                    i += 2;
                }
                "--models" => {
                    models_dir = raw.get(i + 1).map(PathBuf::from);
                    i += 2;
                }
                "--mode" => {
                    let v = raw.get(i + 1).map(String::as_str).unwrap_or("");
                    mode = match v {
                        "ofat" => GridLevel::Ofat,
                        "quick" => GridLevel::Quick,
                        "full" => GridLevel::Full,
                        other => {
                            eprintln!("unknown --mode `{other}` (use ofat|quick|full)");
                            std::process::exit(2);
                        }
                    };
                    i += 2;
                }
                "--iter" => {
                    iterations = raw.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(20);
                    i += 2;
                }
                "--warmup" => {
                    warmup = raw.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(3);
                    i += 2;
                }
                "--custom" => {
                    custom = raw.get(i + 1).cloned();
                    i += 2;
                }
                "--tolerance" => {
                    cer_tolerance = raw.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
                    i += 2;
                }
                "--print-top" => {
                    print_top = raw.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(10);
                    i += 2;
                }
                "--baseline" => {
                    baseline_name = raw.get(i + 1).cloned();
                    i += 2;
                }
                "--quiet" => {
                    quiet = true;
                    i += 1;
                }
                "-h" | "--help" => {
                    print_help();
                    std::process::exit(0);
                }
                other => {
                    eprintln!("unknown flag: {other}");
                    print_help();
                    std::process::exit(2);
                }
            }
        }

        if datasets.is_empty() {
            datasets.push(default_images_dir());
        }
        Self {
            datasets,
            out_dir: out_dir.unwrap_or_else(default_out_dir),
            models_dir,
            mode,
            iterations,
            warmup,
            custom,
            cer_tolerance,
            print_top,
            quiet,
            baseline_name,
        }
    }
}

fn default_images_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tweaks")
        .join("gta3de")
}

fn default_out_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("ocr-bench")
}

fn print_help() {
    eprintln!(
        "ocr_bench — exhaustive OCR engine benchmark. Sweeps every combination of\n\
         the engine settings, measures CPU + RSS + CER, prints progress + top\n\
         performers + Pareto frontier + best-without-accuracy-loss, and saves\n\
         CSV / Markdown / JSON artifacts.\n\
         \n\
         USAGE:\n    \
             cargo run --release -p gr-ocr --example ocr_bench --features mnn -- [FLAGS]\n\
         \n\
         DATASET FLAGS:\n    \
             --images <dir>         One dataset dir (legacy single-dataset shortcut).\n    \
             --datasets <a,b,...>   Multiple dataset dirs (comma-separated). Each\n  \
                                    dir's basename becomes the image-name prefix.\n  \
                                    Default: tweaks/gta3de/\n\
         \n\
         SWEEP FLAGS:\n    \
             --mode ofat|quick|full Which grid to sweep. Default: full. None sweep\n  \
                  thread_count=1, batch_size=1, enable_batch=false,\n  \
                  target_height=64, or max_side_len=320 — each is strictly\n  \
                  worse (max_side_len=320 measurably regresses CER, not\n  \
                  just slower) or has simply never won a sweep.\n  \
                  ofat  — 14 configs, one knob at a time.\n  \
                  quick — 73 configs, drops always-wasteful axes.\n  \
                  full  — 109 configs, every combination of every axis.\n    \
             --custom <json>       JSON Vec<EngineConfig>, overrides --mode.\n    \
             --iter <n>            Measured iterations per (combo, image). Default: 20\n    \
             --warmup <n>          Warmup iterations before measurement. Default: 3\n\
         \n\
         OUTPUT FLAGS:\n    \
             --out <dir>            Output dir. Default: target/ocr-bench/\n    \
             --models <dir>         OCR models dir. Default: search ./resources/ocr-models\n    \
             --tolerance <f>        Relative CER tolerance for \"best without\n  \
                                    accuracy loss\" (0.0 = strict). Default: 0.0\n    \
             --baseline <name>      Baseline config name. Default: \"baseline\".\n    \
             --print-top <n>        How many top performers to print at the end.\n  \
                                    Default: 10\n    \
             --quiet                Suppress per-combo progress.\n\
         \n\
         -h, --help                Print this help."
    );
}

fn run(args: Args) -> Result<(), String> {
    std::fs::create_dir_all(&args.out_dir).map_err(|e| format!("create out_dir: {e}"))?;

    eprintln!("ocr_bench: loading {} dataset(s)", args.datasets.len());
    let images = load_datasets(&args.datasets)?;
    eprintln!("ocr_bench: loaded {} image(s)", images.len());
    for img in &images {
        let dim = (img.prepared.width(), img.prepared.height());
        let gt = if img.ground_truth.is_some() {
            "with-ground-truth"
        } else {
            "no-ground-truth"
        };
        if !args.quiet {
            eprintln!("  - {} ({}x{}, {})", img.name, dim.0, dim.1, gt);
        }
    }

    let models_dir = args
        .models_dir
        .clone()
        .or_else(default_models_dir)
        .ok_or_else(|| "could not find OCR models; pass --models <dir>".to_string())?;
    eprintln!("ocr_bench: models dir = {}", models_dir.display());

    let defaults = EngineConfig::baseline();
    let configs = match args.custom.as_deref() {
        Some(json) => parse_custom_configs(json)?,
        None => BenchConfig::grid(&defaults, args.mode),
    };
    eprintln!(
        "ocr_bench: sweeping {} config(s) ({} warmup + {} measured iterations × {} image(s))",
        configs.len(),
        args.warmup,
        args.iterations,
        images.len()
    );
    if configs.len() >= 100 && !args.quiet {
        eprintln!(
            "ocr_bench: only a thread_count change reloads the MNN engines; every other knob is \
             applied in place, so most of these configs cost roughly `iterations` real inference \
             passes, not a reload. thread_count is swept first (lower thread counts run slower \
             per pass) — the ETA below uses a trailing window so it adapts as the sweep moves \
             between thread counts, instead of averaging over the whole run"
        );
    }

    let sweep_cfg = BenchConfig {
        images: images.clone(),
        configs: configs.clone(),
        warmup: args.warmup,
        iterations: args.iterations,
        models_dir: models_dir.clone(),
    };

    let started_at = iso_timestamp(SystemTime::now());

    let mut progress = SweepProgressPrinter::new(configs.len(), args.quiet);
    let results = run_sweep_with_progress(sweep_cfg, |step| progress.on_step(step));

    let finished_at = iso_timestamp(SystemTime::now());

    let summary = build_summary(
        results.clone(),
        &images,
        started_at,
        finished_at,
        Some(models_dir.clone()),
    );

    // Print every run, in the order they executed (so the operator can see
    // what changed at each step). Sorted by `name` to be readable.
    if !args.quiet {
        eprintln!("\nAll runs ({} configs):", summary.configs.len());
        for cfg in &summary.configs {
            let cer = cfg
                .grand_mean_cer
                .map(|v| format!("{v:.4}"))
                .unwrap_or_else(|| "N/A".into());
            let err = cfg
                .error
                .as_deref()
                .map(|e| format!(" [ERROR: {e}]"))
                .unwrap_or_default();
            eprintln!(
                "  {:<70} {:>7.2} ms | peak_rss {:>6.1} MB | cer {} {}",
                cfg.config.name, cfg.grand_mean_total_ms, cfg.grand_peak_rss_mb, cer, err
            );
        }
    }

    let stamp = iso_timestamp(SystemTime::now()).replace([':', '.'], "_");
    let csv_path = args.out_dir.join(format!("run-{stamp}.csv"));
    let md_path = args.out_dir.join(format!("run-{stamp}.md"));
    let json_path = args.out_dir.join(format!("run-{stamp}.json"));
    write_csv(&summary, &csv_path)?;
    write_markdown(&summary, &md_path)?;
    write_json(&summary, &json_path)?;
    eprintln!("\nocr_bench: artifacts:");
    eprintln!("  CSV  -> {}", csv_path.display());
    eprintln!("  MD   -> {}", md_path.display());
    eprintln!("  JSON -> {}", json_path.display());

    print_top_n(&summary, args.print_top);
    print_pareto(&summary);
    print_best_without_loss(&summary, &args.baseline_name, args.cer_tolerance);

    Ok(())
}

/// Prints one line per config as the sweep runs, plus a live ETA off a
/// trailing window of recent per-config times (not the whole-run average).
/// `thread_count` is swept outermost (see `generate_combinations`) and lower
/// thread counts run genuinely slower per call, so a grid's early configs
/// can be its slowest block by a wide margin. A whole-run average computed
/// while still inside that block wildly overshoots the true remaining time;
/// windowing to the last few configs tracks the current block instead and
/// corrects itself once the sweep moves to a faster `thread_count`.
///
/// Without this printer the sweep prints nothing for however long the whole
/// grid takes (minutes, for full/quick) — every config lands here whether it
/// succeeded, failed validation, or errored loading a model, so a stall is
/// always visible as the last printed line.
struct SweepProgressPrinter {
    total: usize,
    quiet: bool,
    recent: std::collections::VecDeque<f64>,
}

/// How many of the most recent configs the ETA averages over. Small enough
/// to react within a couple of `thread_count` blocks, large enough to not
/// be thrown off by one unusually slow/fast config.
const ETA_WINDOW: usize = 12;

impl SweepProgressPrinter {
    fn new(total: usize, quiet: bool) -> Self {
        Self {
            total,
            quiet,
            recent: std::collections::VecDeque::with_capacity(ETA_WINDOW),
        }
    }

    fn on_step(&mut self, step: &SweepStep) {
        let done = step.index + 1;
        if self.recent.len() == ETA_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(step.config_elapsed.as_secs_f64());

        if self.quiet {
            return;
        }
        let reload = if step.reloaded { "reload" } else { "cached" };
        let cer = step
            .result
            .grand_mean_cer
            .map(|v| format!("{v:.4}"))
            .unwrap_or_else(|| "N/A".into());
        let status = step
            .result
            .error
            .as_deref()
            .map(|e| format!(" [ERROR: {e}]"))
            .unwrap_or_default();
        let sweep_elapsed = step.sweep_elapsed.as_secs_f64();
        let recent_avg = self.recent.iter().sum::<f64>() / self.recent.len() as f64;
        let remaining = self.total.saturating_sub(done);
        let eta = recent_avg * remaining as f64;
        eprintln!(
            "ocr_bench: [{done:>4}/{:>4}] {:<55} {:>7.1} ms | cer {:<7} | {:<6} | {:>6.1}s elapsed, ~{:>6.1}s left{status}",
            self.total,
            step.result.config.name,
            step.config_elapsed.as_secs_f64() * 1000.0,
            cer,
            reload,
            sweep_elapsed,
            eta,
        );
    }
}

fn print_top_n(summary: &BenchSummary, n: usize) {
    let rows = summary.aggregated();
    if rows.is_empty() {
        return;
    }
    eprintln!("\nTop {} by mean_total_ms (sorted ascending):", n);
    let take = rows.len().min(n);
    for row in rows.iter().take(take) {
        let cer = row
            .mean_cer
            .map(|v| format!("{v:.4}"))
            .unwrap_or_else(|| "N/A".into());
        let speedup = row
            .speedup_vs_baseline
            .map(|v| format!("{v:.2}x"))
            .unwrap_or_else(|| "-".into());
        let rss = row
            .rss_delta_vs_baseline_mb
            .map(|v| format!("{v:+.1}"))
            .unwrap_or_else(|| "-".into());
        eprintln!(
            "  {:<60} {:>7.2} ms | rss Δ {:>6} | speedup {:>5} | cer {}",
            row.name, row.mean_total_ms, rss, speedup, cer
        );
    }
}

fn print_pareto(summary: &BenchSummary) {
    let frontier = summary.pareto_frontier();
    if frontier.is_empty() {
        return;
    }
    eprintln!(
        "\nPareto frontier ({} configs — each is fastest-or-most-accurate vs the others):",
        frontier.len()
    );
    for row in &frontier {
        let cer = row
            .mean_cer
            .map(|v| format!("{v:.4}"))
            .unwrap_or_else(|| "N/A".into());
        eprintln!(
            "  {:<60} {:>7.2} ms | cer {} | peak_rss {:>6.1} MB",
            row.name, row.mean_total_ms, cer, row.peak_rss_mb
        );
    }
}

fn print_best_without_loss(
    summary: &BenchSummary,
    baseline_name: &Option<String>,
    cer_tolerance: f64,
) {
    let baseline = baseline_name
        .clone()
        .or_else(|| default_baseline(summary))
        .unwrap_or_else(|| "baseline".to_owned());
    match summary.find_best_without_loss(&baseline, cer_tolerance) {
        Some(row) => {
            eprintln!(
                "\nBest performance WITHOUT accuracy loss (tolerance = {:.1}%):",
                cer_tolerance * 100.0
            );
            eprintln!("  config: {}", row.name);
            eprintln!("  change: {}", row.change);
            eprintln!("  mean_total_ms: {:.2}", row.mean_total_ms);
            eprintln!("  mean_cer: {:?}", row.mean_cer);
            eprintln!("  speedup_vs_baseline: {:?}", row.speedup_vs_baseline);
            eprintln!(
                "  rss_delta_vs_baseline_mb: {:?}",
                row.rss_delta_vs_baseline_mb
            );
            eprintln!("  cer_delta_vs_baseline: {:?}", row.cer_delta_vs_baseline);
            let aggregated = summary.aggregated();
            let baseline_row = aggregated.iter().find(|r| r.name == baseline);
            if let Some(b) = baseline_row {
                let baseline_cer = b.mean_cer.unwrap_or(0.0);
                let row_cer = row.mean_cer.unwrap_or(0.0);
                if baseline_cer > 0.0 {
                    let rel = (row_cer - baseline_cer) / baseline_cer;
                    eprintln!(
                        "  → CER {:.3} vs baseline {:.3} (relative change {:+.1}%)",
                        row_cer,
                        baseline_cer,
                        rel * 100.0
                    );
                }
            }
        }
        None => {
            eprintln!(
                "ocr_bench: no config found within the {cer_tolerance:.1}% CER tolerance; \
                 baseline was `{baseline}`"
            );
        }
    }
}

fn parse_custom_configs(json: &str) -> Result<Vec<EngineConfig>, String> {
    serde_json::from_str::<Vec<EngineConfig>>(json).map_err(|e| format!("custom JSON parse: {e}"))
}

fn default_models_dir() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("resources/ocr-models"),
        PathBuf::from("crates/gr-tauri/resources/ocr-models"),
        PathBuf::from("target/hook-resources/hook/ocr-models"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("resources")
            .join("ocr-models"),
    ];
    for c in &candidates {
        if has_required_models(c) {
            return Some(c.clone());
        }
    }
    None
}

fn has_required_models(dir: &Path) -> bool {
    dir.join("det.mnn").exists() && dir.join("rec.mnn").exists() && dir.join("keys.txt").exists()
}

fn iso_timestamp(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, mo, d, h, mi, s) = epoch_to_ymdhms(secs as i64);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn epoch_to_ymdhms(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let h = (rem / 3600) as u32;
    let mi = ((rem % 3600) / 60) as u32;
    let s = (rem % 60) as u32;
    let (y, m, d) = days_to_ymd(days);
    (y, m, d, h, mi, s)
}

fn days_to_ymd(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m, d)
}
