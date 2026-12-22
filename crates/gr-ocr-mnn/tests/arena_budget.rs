//! Measures what each pooled MNN session actually costs in process RSS.
//!
//! Run with:
//! `cargo test -p gr-ocr-mnn --test arena_budget -- --nocapture --ignored`
//!
//! The measurement uses `K32GetProcessMemoryInfo`, so it is a Windows-only
//! integration test; the Linux workspace test job deliberately skips it.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use gr_ocr_mnn::{MemoryMode, Model, PowerMode, Precision, Runtime, RuntimeConfig, Shape};

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(
        process: isize,
        counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

/// Current working set (what Task Manager shows), in MB.
fn rss_mb() -> f64 {
    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<ProcessMemoryCounters>() as u32,
        )
    };
    assert!(ok != 0, "K32GetProcessMemoryInfo failed");
    counters.working_set_size as f64 / (1024.0 * 1024.0)
}

fn models_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/ocr-models");
    dir.join("rec.mnn").is_file().then_some(dir)
}

/// The shipped defaults, mirrored from `gr-ocr-engine`'s manifest so this test
/// doesn't need a dependency on that crate.
const REC_HEIGHT: i32 = 48;
const REC_WIDTH_BUCKETS: [i32; 6] = [160, 240, 320, 480, 640, 960];
const DET_SHAPE: (i32, i32) = (192, 960);

/// Builds a det session plus every rec bucket under one runtime config and
/// reports what the whole working set costs, plus warm inference latency.
fn measure_config(
    dir: &Path,
    threads: u32,
    memory: MemoryMode,
    precision: Precision,
) -> (f64, f64, f64) {
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(threads)
            .with_precision(precision)
            .with_memory(memory)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");

    let before = rss_mb();
    let det_model = Model::open(&dir.join("det.mnn"), &runtime).expect("det.mnn loads");
    let rec_model = Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads");

    let det_shape = Shape::nchw(1, 3, DET_SHAPE.0, DET_SHAPE.1).expect("valid shape");
    let mut det = det_model.session(det_shape).expect("det session");
    det.input_mut().fill(0.25);
    det.run().expect("det forward pass");
    let start = std::time::Instant::now();
    det.run().expect("det forward pass");
    let det_ms = start.elapsed().as_secs_f64() * 1000.0;

    let mut rec_sessions = Vec::new();
    for width in REC_WIDTH_BUCKETS {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
        let mut session = rec_model.session(shape).expect("rec session");
        session.input_mut().fill(0.25);
        session.run().expect("rec forward pass");
        rec_sessions.push(session);
    }
    // Warm latency on the widest bucket, the worst case.
    let widest = rec_sessions.last_mut().expect("six buckets");
    let start = std::time::Instant::now();
    widest.run().expect("rec forward pass");
    let rec_ms = start.elapsed().as_secs_f64() * 1000.0;

    let resident = rss_mb() - before;
    (resident, det_ms, rec_ms)
}

/// First-visit resize cost: growing the arena to a shape the session has never
/// held, versus returning to one it has. The steady-state number hides this,
/// and it is what a live session pays as new buckets appear.
#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_first_visit_resize_cost() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(4)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");
    let model = Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads");

    println!("\n=== rec: first visit to each bucket vs. a revisit ===");
    let first = Shape::nchw(1, 3, REC_HEIGHT, REC_WIDTH_BUCKETS[0]).expect("valid shape");
    let mut session = model.session(first).expect("rec session");

    // Ascending: every step grows the arena for the first time.
    for width in REC_WIDTH_BUCKETS {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
        let start = std::time::Instant::now();
        session.resize(shape).expect("resize");
        let resize_ms = start.elapsed().as_secs_f64() * 1000.0;
        session.input_mut().fill(0.25);
        let start = std::time::Instant::now();
        session.run().expect("run");
        let run_ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("  first visit  width {width:3}: resize {resize_ms:6.2} ms, run {run_ms:6.1} ms");
    }

    // Descending: every shape has now been seen, so the arena is already big
    // enough and nothing needs to grow.
    for width in REC_WIDTH_BUCKETS.iter().rev() {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, *width).expect("valid shape");
        let start = std::time::Instant::now();
        session.resize(shape).expect("resize");
        let resize_ms = start.elapsed().as_secs_f64() * 1000.0;
        session.input_mut().fill(0.25);
        session.run().expect("run");
        println!("  revisit      width {width:3}: resize {resize_ms:6.2} ms");
    }
    println!("=== end ===\n");
}

/// Resize cost on the *detection* graph, which is far larger than the
/// recognition one. A stable ROI never resizes, but a multi-ROI preset cycles
/// geometries every tick, so this is the number that decides whether capacity 1
/// is safe for the detector.
#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_detector_resize_cost() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(4)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");
    let model = Model::open(&dir.join("det.mnn"), &runtime).expect("det.mnn loads");

    let a = Shape::nchw(1, 3, 192, 960).expect("valid shape");
    let b = Shape::nchw(1, 3, 128, 960).expect("valid shape");

    println!("\n=== detector: resize vs pinned ===");

    // Steady-state pinned run, for reference.
    let mut pinned = model.session(a).expect("det session");
    pinned.input_mut().fill(0.25);
    pinned.run().expect("run");
    let start = std::time::Instant::now();
    pinned.run().expect("run");
    println!(
        "  pinned run (no resize)          : {:6.1} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );

    // Alternating geometries on one session, after both have been seen.
    let mut single = model.session(a).expect("det session");
    for shape in [a, b, a, b] {
        single.resize(shape).expect("resize");
        single.input_mut().fill(0.25);
        single.run().expect("run");
    }
    let mut resize_ms = 0.0;
    let mut run_ms = 0.0;
    const N: u32 = 6;
    for i in 0..N {
        let target = if i % 2 == 0 { b } else { a };
        let start = std::time::Instant::now();
        single.resize(target).expect("resize");
        resize_ms += start.elapsed().as_secs_f64() * 1000.0;
        single.input_mut().fill(0.25);
        let start = std::time::Instant::now();
        single.run().expect("run");
        run_ms += start.elapsed().as_secs_f64() * 1000.0;
    }
    println!(
        "  resize between two geometries   : {:6.1} ms  (then run {:6.1} ms)",
        resize_ms / f64::from(N),
        run_ms / f64::from(N)
    );

    // And the *same* shape requested repeatedly — the stable-ROI case, which
    // must cost nothing because `Session::resize` early-outs.
    let mut same_ms = 0.0;
    for _ in 0..N {
        let start = std::time::Instant::now();
        single.resize(single.input_shape()).expect("resize");
        same_ms += start.elapsed().as_secs_f64() * 1000.0;
    }
    println!(
        "  resize to the same shape (no-op): {:6.3} ms",
        same_ms / f64::from(N)
    );
    println!("=== end ===\n");
}

/// Pool-of-pinned-sessions vs. one session resized between shapes: the memory
/// and latency consequences of the core architectural choice.
#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_pool_versus_single_resizing_session() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(4)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");

    println!("\n=== rec: pool of pinned sessions vs one resizing session ===");

    // (a) One session per width bucket, all resident.
    let before = rss_mb();
    let model = Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads");
    let mut pinned = Vec::new();
    for width in REC_WIDTH_BUCKETS {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
        let mut s = model.session(shape).expect("rec session");
        s.input_mut().fill(0.25);
        s.run().expect("rec forward pass");
        pinned.push(s);
    }
    let pool_mb = rss_mb() - before;
    // Warm run on an already-pinned session: no resize to pay.
    let widest = pinned.last_mut().expect("six buckets");
    let start = std::time::Instant::now();
    widest.run().expect("rec forward pass");
    let pinned_run_ms = start.elapsed().as_secs_f64() * 1000.0;
    drop(pinned);
    drop(model);

    // (b) One session, resized across the same six widths.
    let before = rss_mb();
    let model = Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads");
    let first = Shape::nchw(1, 3, REC_HEIGHT, REC_WIDTH_BUCKETS[0]).expect("valid shape");
    let mut single = model.session(first).expect("rec session");
    for width in REC_WIDTH_BUCKETS {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
        single.resize(shape).expect("resize to bucket");
        single.input_mut().fill(0.25);
        single.run().expect("rec forward pass");
    }
    let single_mb = rss_mb() - before;

    // Cost of switching shape, measured on a session that has already seen both
    // (the steady state after the arena has grown to its ceiling).
    let narrow = Shape::nchw(1, 3, REC_HEIGHT, REC_WIDTH_BUCKETS[0]).expect("valid shape");
    let wide = Shape::nchw(1, 3, REC_HEIGHT, REC_WIDTH_BUCKETS[5]).expect("valid shape");
    let mut switch_ms = 0.0;
    const SWITCHES: u32 = 10;
    for i in 0..SWITCHES {
        let target = if i % 2 == 0 { wide } else { narrow };
        let start = std::time::Instant::now();
        single.resize(target).expect("resize");
        switch_ms += start.elapsed().as_secs_f64() * 1000.0;
        single.input_mut().fill(0.25);
        single.run().expect("rec forward pass");
    }
    switch_ms /= f64::from(SWITCHES);

    println!("  pool of 6 pinned sessions : {pool_mb:6.1} MB   run {pinned_run_ms:5.1} ms, no resize cost");
    println!("  one resizing session      : {single_mb:6.1} MB   resize {switch_ms:5.1} ms per shape change");
    println!(
        "  --> memory saved {:.1} MB, cost {switch_ms:.1} ms on each bucket change",
        pool_mb - single_mb
    );
    println!("=== end ===\n");
}

/// The detector's arena is paid *per distinct ROI geometry*, and its input is
/// the ROI downscaled to the `limit_side_len` budget then snapped to align=32.
/// A preset with several differently-sized ROIs pays this several times over.
#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_detector_cost_by_roi_size() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(4)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");

    println!("\n=== detector arena by input geometry ===");
    println!(
        "{:<24} {:>10} {:>10}",
        "det input (HxW)", "RSS MB", "run ms"
    );

    // Representative subtitle-strip geometries after the 960 budget + align 32.
    for (h, w) in [(64, 640), (96, 960), (128, 960), (192, 960), (320, 960)] {
        let before = rss_mb();
        let model = Model::open(&dir.join("det.mnn"), &runtime).expect("det.mnn loads");
        let shape = Shape::nchw(1, 3, h, w).expect("valid shape");
        let mut session = model.session(shape).expect("det session");
        session.input_mut().fill(0.25);
        session.run().expect("det forward pass");
        let start = std::time::Instant::now();
        session.run().expect("det forward pass");
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let mb = rss_mb() - before;
        println!("{:<24} {mb:>10.1} {ms:>10.1}", format!("{h}x{w}"));
        drop(session);
        drop(model);
    }
    println!("=== end ===\n");
}

#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_runtime_config_tradeoffs() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };

    println!("\n=== runtime config sweep (det + all 6 rec buckets resident) ===");
    println!(
        "{:<34} {:>10} {:>10} {:>10}",
        "config", "RSS MB", "det ms", "rec ms"
    );

    for threads in [1_u32, 2, 4, 8] {
        let (mb, det_ms, rec_ms) = measure_config(&dir, threads, MemoryMode::Low, Precision::Low);
        println!(
            "{:<34} {mb:>10.1} {det_ms:>10.1} {rec_ms:>10.1}",
            format!("threads={threads} mem=Low prec=Low")
        );
    }
    for memory in [MemoryMode::Normal, MemoryMode::High] {
        let (mb, det_ms, rec_ms) = measure_config(&dir, 4, memory, Precision::Low);
        println!(
            "{:<34} {mb:>10.1} {det_ms:>10.1} {rec_ms:>10.1}",
            format!("threads=4 mem={memory:?} prec=Low")
        );
    }
    println!("=== end ===\n");
}

#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_arena_cost_per_pooled_shape() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no rec.mnn under resources/ocr-models");
        return;
    };

    // Same runtime configuration the engine ships with (`MnnBackendFactory::cpu`).
    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_threads(4)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High),
    )
    .expect("CPU runtime is always available");

    let base = rss_mb();
    println!("\n=== MNN arena budget ===");
    println!("baseline RSS before any model load: {base:8.1} MB");

    let det_model = Model::open(&dir.join("det.mnn"), &runtime).expect("det.mnn loads");
    let rec_model = Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads");
    let after_load = rss_mb();
    println!(
        "after loading det.mnn + rec.mnn weights:  {after_load:8.1} MB  (+{:.1})",
        after_load - base
    );

    // Detector: one session at the real subtitle geometry.
    let mut prev = after_load;
    let det_shape = Shape::nchw(1, 3, DET_SHAPE.0, DET_SHAPE.1).expect("valid shape");
    let mut det_session = det_model.session(det_shape).expect("det session");
    det_session.input_mut().fill(0.25);
    det_session.run().expect("det forward pass");
    let now = rss_mb();
    println!(
        "det  1x3x{}x{}:{:>28} MB  (+{:.1})",
        DET_SHAPE.0,
        DET_SHAPE.1,
        format!("{now:.1}"),
        now - prev
    );
    prev = now;

    // Recognizer: every width bucket, created and run one at a time, exactly as
    // a live session fills them in as different line widths appear.
    let mut rec_sessions = Vec::new();
    let mut rec_total = 0.0;
    for width in REC_WIDTH_BUCKETS {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
        let mut session = rec_model.session(shape).expect("rec session");
        session.input_mut().fill(0.25);
        session.run().expect("rec forward pass");
        rec_sessions.push(session);

        let now = rss_mb();
        let delta = now - prev;
        rec_total += delta;
        println!(
            "rec  1x3x{REC_HEIGHT}x{width}:{:>27} MB  (+{delta:.1})",
            format!("{now:.1}")
        );
        prev = now;
    }

    println!("---");
    println!("all 6 rec buckets resident cost:         {rec_total:8.1} MB");
    println!("total after det + all rec buckets:       {prev:8.1} MB");

    // Dropping the sessions must actually give the arenas back — this is the
    // property the pool's eviction policy depends on.
    drop(rec_sessions);
    let after_drop = rss_mb();
    println!(
        "after dropping all 6 rec sessions:       {after_drop:8.1} MB  ({:+.1})",
        after_drop - prev
    );

    // What an LRU eviction actually costs when the evicted bucket comes back:
    // rebuilding the session, versus just running one that is already resident.
    println!("---");
    println!("resident cost under a capped pool (the fix):");
    for width in [REC_WIDTH_BUCKETS[0], REC_WIDTH_BUCKETS[5]] {
        let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");

        let start = std::time::Instant::now();
        let mut session = rec_model.session(shape).expect("rec session");
        let build = start.elapsed();

        session.input_mut().fill(0.25);
        let start = std::time::Instant::now();
        session.run().expect("rec forward pass");
        let first_run = start.elapsed();

        let start = std::time::Instant::now();
        session.run().expect("rec forward pass");
        let warm_run = start.elapsed();

        println!(
            "  width {width:3}: build {:6.1} ms | first run {:6.1} ms | warm run {:6.1} ms",
            build.as_secs_f64() * 1000.0,
            first_run.as_secs_f64() * 1000.0,
            warm_run.as_secs_f64() * 1000.0
        );
    }

    // What a capped pool actually holds: drive the same six widths through a
    // pool with a ceiling and read the resident cost at the end.
    for capacity in [3_usize, 4, 6] {
        let base = rss_mb();
        let mut pool = gr_ocr_mnn::SessionPool::with_capacity(
            Model::open(&dir.join("rec.mnn"), &runtime).expect("rec.mnn loads"),
            capacity,
        );
        for width in REC_WIDTH_BUCKETS {
            let shape = Shape::nchw(1, 3, REC_HEIGHT, width).expect("valid shape");
            let session = pool.get_mut(shape).expect("capped pool serves every width");
            session.input_mut().fill(0.25);
            session.run().expect("rec forward pass");
        }
        let resident = rss_mb() - base;
        println!(
            "  pool capacity {capacity}: {} sessions resident, {resident:5.1} MB after visiting all 6 widths",
            pool.len()
        );
        drop(pool);
    }
    println!("=== end ===\n");
}
