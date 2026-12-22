//! Smoke tests for the benchmark framework. No MNN dependency — exercises
//! the data-loading, validation, and I/O code paths against synthetic
//! fixtures so the framework works even when the `mnn` feature is off.

use std::fs;
use std::path::Path;

use gr_ocr::{validate, write_csv, write_markdown, BenchConfig, BenchSummary, EngineConfig};
use image::GenericImageView;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("gr_ocr_bench_test_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Build a minimal hand-crafted PNG. 1×1 RGB, pink. Used by the tests that
/// need a real PNG file on disk so `image::open` can decode it (the
/// `gr-ocr` crate builds `image` with `default-features = false`, so
/// `image::save` would fail without the `png` feature).
fn write_test_png(path: &Path) {
    let mut buf = Vec::new();
    let mut encoder = png::Encoder::new(&mut buf, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 255]).unwrap();
    drop(writer);
    fs::write(path, &buf).unwrap();
}

#[test]
fn validate_rejects_zero_thread_count() {
    let cfg = EngineConfig {
        name: "bad".to_owned(),
        thread_count: Some(0),
        ..EngineConfig::default()
    };
    assert!(validate(&cfg).is_err());
}

#[test]
fn validate_rejects_oversized_max_side_len() {
    let cfg = EngineConfig {
        name: "bad".to_owned(),
        max_side_len: Some(8192),
        ..EngineConfig::default()
    };
    assert!(validate(&cfg).is_err());
}

#[test]
fn validate_rejects_out_of_range_score_threshold() {
    let cfg = EngineConfig {
        name: "bad".to_owned(),
        score_threshold: Some(1.5),
        ..EngineConfig::default()
    };
    assert!(validate(&cfg).is_err());
}

#[test]
fn validate_accepts_a_legal_default() {
    let cfg = EngineConfig::baseline();
    assert!(validate(&cfg).is_ok());
}

#[test]
fn default_ofat_includes_baseline_and_a_few_combinations() {
    let out = BenchConfig::default_ofat(&EngineConfig::baseline());
    assert!(out.iter().any(|c| c.name == "baseline"));
    let names: Vec<&str> = out.iter().map(|c| c.name.as_str()).collect();
    assert!(names.iter().any(|n| n.starts_with("thread_count=")));
    assert!(names.iter().any(|n| n.starts_with("max_side_len=")));
    assert!(names.iter().any(|n| n.starts_with("batch_size=")));
    assert!(names.iter().any(|n| n.starts_with("target_height=")));
    assert!(names.iter().any(|n| n.starts_with("score_threshold=")));
    // baseline + 3 thread_count + 3 max_side_len + 3 batch_size +
    // 2 target_height + 2 score_threshold = 14.
    assert_eq!(out.len(), 14, "got {} configs from OFAT", out.len());
}

#[test]
fn write_csv_and_markdown_produce_files() {
    let dir = temp_dir("io");
    let summary = BenchSummary {
        configs: vec![],
        baseline: Some("baseline".to_owned()),
        started_at: "2026-01-01T00:00:00Z".to_owned(),
        finished_at: "2026-01-01T00:01:00Z".to_owned(),
        images: vec![],
        models_dir: None,
    };
    let csv = dir.join("summary.csv");
    let md = dir.join("summary.md");
    write_csv(&summary, &csv).unwrap();
    write_markdown(&summary, &md).unwrap();
    let csv_contents = fs::read_to_string(&csv).unwrap();
    assert!(csv_contents.starts_with("combo,image,iter,"));
    let md_contents = fs::read_to_string(&md).unwrap();
    assert!(md_contents.contains("# OCR Benchmark Run"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_dataset_reads_ground_truth() {
    let dir = temp_dir("dataset");
    write_test_png(&dir.join("1.png"));
    fs::write(dir.join("1.txt"), "hello world").unwrap();
    let images = gr_ocr::load_dataset(&dir).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].name, "1");
    assert_eq!(images[0].ground_truth.as_deref(), Some("hello world"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_dataset_crops_with_preset_when_present() {
    let dir = temp_dir("dataset_preset");
    write_test_png(&dir.join("1.png"));
    let preset = r#"{
        "rois": [{
            "name": "roi",
            "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
            "geometry": { "mode": "stretch" },
            "preprocessing": [{ "kind": "grayscale" }],
            "strip_speaker_prefix": false
        }]
    }"#;
    fs::write(dir.join("preset.json"), preset).unwrap();
    let images = gr_ocr::load_dataset(&dir).unwrap();
    assert_eq!(images.len(), 1);
    // 1×1 PNG → crop is also 1×1, but it gets grayscale preprocessed.
    assert_eq!(images[0].prepared.width(), 1);
    assert_eq!(images[0].prepared.height(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_dataset_skips_non_png_files() {
    let dir = temp_dir("dataset_skip");
    fs::write(dir.join("readme.txt"), "noise").unwrap();
    write_test_png(&dir.join("1.png"));
    let images = gr_ocr::load_dataset(&dir).unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].name, "1");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn empty_dir_returns_error() {
    let dir = temp_dir("dataset_empty");
    let err = gr_ocr::load_dataset(&dir).unwrap_err();
    assert!(err.contains("no PNGs"), "got: {err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn engine_config_serialization_round_trips() {
    let cfg = EngineConfig {
        name: "thread_count=8".to_owned(),
        thread_count: Some(8),
        max_side_len: None,
        score_threshold: None,
        batch_size: Some(4),
        enable_batch: Some(true),
        target_height: None,
    };
    let json = serde_json::to_string(&cfg).unwrap();
    let back: EngineConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(cfg, back);
}

#[test]
fn aggregated_sorts_by_mean_total_ms_ascending() {
    let summary = BenchSummary {
        configs: vec![
            gr_ocr::BenchResult {
                config: EngineConfig {
                    name: "slow".into(),
                    ..EngineConfig::default()
                },
                per_image: vec![],
                grand_mean_total_ms: 100.0,
                grand_p95_total_ms: 100.0,
                grand_peak_rss_mb: 0.0,
                grand_mean_cer: None,
                error: None,
            },
            gr_ocr::BenchResult {
                config: EngineConfig {
                    name: "fast".into(),
                    ..EngineConfig::default()
                },
                per_image: vec![],
                grand_mean_total_ms: 10.0,
                grand_p95_total_ms: 10.0,
                grand_peak_rss_mb: 0.0,
                grand_mean_cer: None,
                error: None,
            },
        ],
        baseline: Some("slow".to_owned()),
        started_at: String::new(),
        finished_at: String::new(),
        images: vec![],
        models_dir: None,
    };
    let rows = summary.aggregated();
    assert_eq!(rows[0].name, "fast");
    assert_eq!(rows[1].name, "slow");
    // speedup_vs_baseline for "fast" should be 100/10 = 10x.
    let speedup = rows[0].speedup_vs_baseline.unwrap();
    assert!((speedup - 10.0).abs() < 0.01, "speedup was {speedup}");
}

#[test]
fn benchmark_uses_default_tweaks_dir_when_no_explicit_path() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tweaks")
        .join("gta3de");
    assert!(p.exists(), "tweaks dir missing: {}", p.display());
}

#[test]
fn load_default_tweaks_dataset() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tweaks")
        .join("gta3de");
    let images = gr_ocr::load_dataset(&p).unwrap();
    assert!(!images.is_empty(), "tweaks dataset should be non-empty");
    for img in &images {
        assert!(img.prepared.width() > 0 && img.prepared.height() > 0);
    }
    // preset.json + settings.json are present, so the prepared crop should
    // be smaller than the original 1920×1080 frame.
    let dims = images[0].prepared.dimensions();
    assert!(dims.0 < 1920, "preset should crop horizontally");
    assert!(dims.1 < 1080, "preset should crop vertically");
}

#[test]
fn load_datasets_loads_multiple_directories() {
    // Use a parent dir with predictable leaf names so the prefix is
    // stable across test runs (temp_dir appends the PID to the basename
    // to avoid clashes between concurrent runs).
    let parent = temp_dir("multi_parent");
    let dir_a = parent.join("multi_a");
    let dir_b = parent.join("multi_b");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();
    write_test_png(&dir_a.join("a1.png"));
    write_test_png(&dir_b.join("b1.png"));
    let images = gr_ocr::load_datasets(&[dir_a.clone(), dir_b.clone()]).unwrap();
    assert_eq!(images.len(), 2);
    // Names are prefixed with the dataset's basename.
    let names: Vec<&str> = images.iter().map(|i| i.name.as_str()).collect();
    assert!(
        names.iter().any(|n| n.starts_with("multi_a/")),
        "names: {names:?}"
    );
    assert!(
        names.iter().any(|n| n.starts_with("multi_b/")),
        "names: {names:?}"
    );
    let _ = fs::remove_dir_all(&parent);
}

#[test]
fn load_datasets_errors_on_empty_input() {
    let err = gr_ocr::load_datasets(&[]).unwrap_err();
    assert!(err.contains("no dataset"), "got: {err}");
}

#[test]
fn full_grid_has_expected_count() {
    let defaults = EngineConfig::baseline();
    let grid = BenchConfig::full_grid(&defaults);
    // baseline prepended + 3 × 3 × 3 × 2 × 2 = 109
    assert_eq!(grid.len(), 109);
    assert_eq!(grid[0].name, "baseline", "baseline must be first");
    // Each non-baseline config has every axis overridden, and none of the
    // dropped-as-always-worse values (thread_count=1, batch_size=1,
    // enable_batch=false, target_height=64, max_side_len=320) ever appear.
    for c in grid.iter().skip(1) {
        assert!(c.thread_count.is_some());
        assert!(c.max_side_len.is_some());
        assert!(c.batch_size.is_some());
        assert!(c.enable_batch.is_some());
        assert!(c.target_height.is_some());
        assert!(c.score_threshold.is_some());
        assert!(c.name.starts_with("tc"));
        assert_ne!(c.thread_count, Some(1));
        assert_ne!(c.batch_size, Some(1));
        assert_eq!(c.enable_batch, Some(true));
        assert_ne!(c.target_height, Some(64));
        assert_ne!(c.max_side_len, Some(320));
    }
}

#[test]
fn quick_grid_drops_wasteful_axes() {
    let defaults = EngineConfig::baseline();
    let grid = BenchConfig::quick_grid(&defaults);
    // baseline prepended + 3 × 2 × 3 × 2 × 2 = 73.
    assert_eq!(grid.len(), 73);
    assert_eq!(grid[0].name, "baseline");
    for c in grid.iter().skip(1) {
        assert!(c.max_side_len.is_some_and(|v| v <= 640));
        assert_eq!(c.enable_batch, Some(true));
        assert_ne!(c.thread_count, Some(1));
        assert_ne!(c.batch_size, Some(1));
        assert_ne!(c.target_height, Some(64));
        assert_ne!(c.max_side_len, Some(320));
    }
}

#[test]
fn grid_level_ofat_starts_with_baseline() {
    let defaults = EngineConfig::baseline();
    let ofat_grid = BenchConfig::grid(&defaults, gr_ocr::GridLevel::Ofat);
    assert_eq!(ofat_grid.len(), gr_ocr::default_ofat(&defaults).len());
    assert_eq!(ofat_grid, gr_ocr::default_ofat(&defaults));
}

#[test]
fn find_best_without_loss_returns_fastest_within_tolerance() {
    let baseline = gr_ocr::BenchResult {
        config: EngineConfig {
            name: "baseline".into(),
            ..EngineConfig::default()
        },
        per_image: vec![],
        grand_mean_total_ms: 100.0,
        grand_p95_total_ms: 100.0,
        grand_peak_rss_mb: 100.0,
        grand_mean_cer: Some(0.10),
        error: None,
    };
    let faster = gr_ocr::BenchResult {
        config: EngineConfig {
            name: "faster".into(),
            ..EngineConfig::default()
        },
        per_image: vec![],
        grand_mean_total_ms: 60.0,
        grand_p95_total_ms: 60.0,
        grand_peak_rss_mb: 90.0,
        grand_mean_cer: Some(0.11),
        error: None,
    };
    let faster_no_cer = gr_ocr::BenchResult {
        config: EngineConfig {
            name: "faster_no_cer".into(),
            ..EngineConfig::default()
        },
        per_image: vec![],
        grand_mean_total_ms: 40.0,
        grand_p95_total_ms: 40.0,
        grand_peak_rss_mb: 80.0,
        grand_mean_cer: None,
        error: None,
    };
    let summary = gr_ocr::BenchSummary {
        configs: vec![baseline.clone(), faster.clone(), faster_no_cer.clone()],
        baseline: Some("baseline".to_owned()),
        started_at: String::new(),
        finished_at: String::new(),
        images: vec![],
        models_dir: None,
    };
    // Strict: only configs with CER ≤ 0.10; faster loses (0.11 > 0.10).
    let strict = summary.find_best_without_loss("baseline", 0.0).unwrap();
    assert_eq!(strict.name, "baseline", "strict finds only baseline");

    // 10% tolerance: faster qualifies (0.11 ≤ 0.10 × 1.10 = 0.11).
    let relaxed = summary.find_best_without_loss("baseline", 0.10).unwrap();
    assert_eq!(relaxed.name, "faster", "10% tolerance picks faster");
}

#[test]
fn pareto_frontier_drops_dominated_configs() {
    let rows = vec![
        // baseline
        gr_ocr::BenchResult {
            config: EngineConfig {
                name: "baseline".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 100.0,
            grand_p95_total_ms: 100.0,
            grand_peak_rss_mb: 100.0,
            grand_mean_cer: Some(0.10),
            error: None,
        },
        // dominates baseline (faster + same CER)
        gr_ocr::BenchResult {
            config: EngineConfig {
                name: "faster".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 50.0,
            grand_p95_total_ms: 50.0,
            grand_peak_rss_mb: 80.0,
            grand_mean_cer: Some(0.10),
            error: None,
        },
        // dominated by faster (slower + same CER)
        gr_ocr::BenchResult {
            config: EngineConfig {
                name: "slower_same_cer".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 120.0,
            grand_p95_total_ms: 120.0,
            grand_peak_rss_mb: 110.0,
            grand_mean_cer: Some(0.10),
            error: None,
        },
        // Pareto: same speed, better CER
        gr_ocr::BenchResult {
            config: EngineConfig {
                name: "more_accurate".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 100.0,
            grand_p95_total_ms: 100.0,
            grand_peak_rss_mb: 100.0,
            grand_mean_cer: Some(0.05),
            error: None,
        },
    ];
    let summary = gr_ocr::BenchSummary {
        configs: rows,
        baseline: Some("baseline".to_owned()),
        started_at: String::new(),
        finished_at: String::new(),
        images: vec![],
        models_dir: None,
    };
    let frontier = summary.pareto_frontier();
    let names: Vec<&str> = frontier.iter().map(|r| r.name.as_str()).collect();
    assert!(
        names.contains(&"faster"),
        "faster should be on the frontier"
    );
    assert!(
        names.contains(&"more_accurate"),
        "more_accurate should be on the frontier"
    );
    assert!(
        !names.contains(&"baseline"),
        "baseline is dominated by faster"
    );
    assert!(
        !names.contains(&"slower_same_cer"),
        "slower_same_cer is dominated by faster"
    );
}

#[test]
fn default_baseline_falls_back_to_first_config() {
    let summary = gr_ocr::BenchSummary {
        configs: vec![gr_ocr::BenchResult {
            config: EngineConfig {
                name: "first".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 0.0,
            grand_p95_total_ms: 0.0,
            grand_peak_rss_mb: 0.0,
            grand_mean_cer: None,
            error: None,
        }],
        baseline: None,
        started_at: String::new(),
        finished_at: String::new(),
        images: vec![],
        models_dir: None,
    };
    assert_eq!(gr_ocr::default_baseline(&summary).as_deref(), Some("first"));
}

#[test]
fn write_json_round_trips_summary() {
    let dir = temp_dir("json");
    let summary = gr_ocr::BenchSummary {
        configs: vec![gr_ocr::BenchResult {
            config: EngineConfig {
                name: "baseline".into(),
                ..EngineConfig::default()
            },
            per_image: vec![],
            grand_mean_total_ms: 1.0,
            grand_p95_total_ms: 1.0,
            grand_peak_rss_mb: 1.0,
            grand_mean_cer: Some(0.01),
            error: None,
        }],
        baseline: Some("baseline".to_owned()),
        started_at: "2026-01-01T00:00:00Z".to_owned(),
        finished_at: "2026-01-01T00:01:00Z".to_owned(),
        images: vec![],
        models_dir: Some("/tmp/models".to_owned()),
    };
    let path = dir.join("summary.json");
    gr_ocr::write_json(&summary, &path).unwrap();
    let back: gr_ocr::BenchSummary =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back.configs.len(), 1);
    assert_eq!(back.configs[0].config.name, "baseline");
    let _ = fs::remove_dir_all(&dir);
}
