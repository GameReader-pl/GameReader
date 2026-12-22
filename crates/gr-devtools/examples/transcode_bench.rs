//! Benchmark the voice-pack transcode pipeline outside the wizard.
//!
//! The wizard's Audio step reports a single end-to-end number, which can't
//! tell "the decoder is slow" from "our buffering is slow", and it can only
//! be run from a `tauri dev` build — where every crate in the pipeline
//! except libopus itself used to compile at `opt-level = 0`. This runs the
//! exact same `import_pack_clips` batch with no Tauri, no IPC and no UI, and
//! prints the per-stage breakdown from `clip_stats`.
//!
//! Run:
//!   cargo run --release -p gr-devtools --example transcode_bench -- <src-dir> <out-dir> [options]
//!
//! Options:
//!   --limit N     stop after the first N source files (default: all)
//!   --threads N   override the rayon pool size (default: available_parallelism)
//!   --keep        don't delete <out-dir>/audio before starting
//!
//! `<out-dir>` is treated as a pack folder: clips land in `<out-dir>/audio/`,
//! the same layout the wizard produces.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gr_devtools::{
    clip_stage_stats, import_pack_clips, import_thread_count, reset_clip_stage_stats,
    ClipImportItem,
};

/// Extensions `symphonia` is built with codec support for in this crate,
/// plus `.opus` (which the pipeline byte-copies rather than transcodes).
const SOURCE_EXTS: [&str; 9] = [
    "ogg", "opus", "wav", "mp3", "flac", "m4a", "mp4", "aac", "oga",
];

struct Args {
    source_dir: PathBuf,
    out_dir: PathBuf,
    limit: Option<usize>,
    threads: Option<usize>,
    keep: bool,
}

fn parse_args() -> Args {
    let mut positional = Vec::new();
    let mut limit = None;
    let mut threads = None;
    let mut keep = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--limit" => limit = args.next().and_then(|v| v.parse().ok()),
            "--threads" => threads = args.next().and_then(|v| v.parse().ok()),
            "--keep" => keep = true,
            other => positional.push(other.to_owned()),
        }
    }

    if positional.len() < 2 {
        eprintln!("usage: transcode_bench <src-dir> <out-dir> [--limit N] [--threads N] [--keep]");
        std::process::exit(2);
    }

    Args {
        source_dir: PathBuf::from(&positional[0]),
        out_dir: PathBuf::from(&positional[1]),
        limit,
        threads,
        keep,
    }
}

/// Every supported audio file under `dir`, recursively, in a stable order so
/// two runs enumerate the same corpus.
fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => dirs.push(path),
            Ok(t) if t.is_file() => {
                let is_audio = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| SOURCE_EXTS.iter().any(|s| e.eq_ignore_ascii_case(s)));
                if is_audio {
                    files.push(path);
                }
            }
            _ => {}
        }
    }
    files.sort();
    dirs.sort();
    out.extend(files);
    for sub in dirs {
        collect_sources(&sub, out);
    }
}

fn main() {
    let args = parse_args();

    let mut sources = Vec::new();
    collect_sources(&args.source_dir, &mut sources);
    if let Some(limit) = args.limit {
        sources.truncate(limit);
    }
    if sources.is_empty() {
        eprintln!(
            "no supported audio files found under {}",
            args.source_dir.display()
        );
        std::process::exit(1);
    }

    // Ids must be unique or clips overwrite each other; the file stem alone
    // isn't unique across subdirectories, so fall back to the index.
    let mut seen = BTreeSet::new();
    let items: Vec<ClipImportItem> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("clip")
                .to_owned();
            let id = if seen.insert(stem.clone()) {
                stem
            } else {
                format!("{stem}-{index}")
            };
            ClipImportItem {
                trim_silence: false,
                source: source.to_string_lossy().into_owned(),
                id,
            }
        })
        .collect();

    let audio_dir = args.out_dir.join("audio");
    if !args.keep && audio_dir.exists() {
        std::fs::remove_dir_all(&audio_dir).expect("clear previous output");
    }
    std::fs::create_dir_all(&audio_dir).expect("create output dir");

    // `import_pack_clips` builds a pool private to the batch, so an outer
    // rayon pool here would not affect it; `GR_IMPORT_THREADS` is the knob
    // it reads.
    if let Some(threads) = args.threads {
        std::env::set_var("GR_IMPORT_THREADS", threads.to_string());
    }
    // Asked for rather than re-derived, so this can't drift from the pool
    // the batch actually builds (which leaves a core free by default).
    let threads = import_thread_count();
    println!("source dir : {}", args.source_dir.display());
    println!("output dir : {}", audio_dir.display());
    println!("files      : {}", items.len());
    println!(
        "threads    : {threads}{}",
        if args.threads.is_some() {
            " (forced)"
        } else {
            ""
        }
    );
    println!();

    reset_clip_stage_stats();
    let start = Instant::now();
    let progress = |_done: u32, _total: u32| {};
    let result = import_pack_clips(&args.out_dir, &items, &progress).expect("import batch");
    let wall = start.elapsed().as_secs_f64();

    let failures: Vec<_> = result.outcomes.iter().filter(|o| !o.ok).collect();
    let stats = clip_stage_stats();

    println!();
    println!("{:=<58}", "");
    println!("Wall clock       : {wall:.2} s");
    println!(
        "Throughput       : {:.1} files/s ({:.4} s/file)",
        items.len() as f64 / wall,
        wall / items.len() as f64
    );
    if let Some(first_k) = result.timings.first_thousand_files_secs {
        println!("First 1,000      : {first_k:.2} s");
    }
    println!("Failed           : {}", failures.len());
    println!("{:-<58}", "");
    println!("Transcoded       : {}", stats.transcoded_files);
    println!("Copied (.opus)   : {}", stats.copied_files);
    println!(
        "Audio decoded    : {:.1} s ({:.0}x realtime across {threads} threads)",
        stats.decoded_audio_secs,
        stats.decoded_audio_secs / wall
    );
    if stats.transcoded_files > 0 {
        println!(
            "Mean clip        : {:.3} s ({} samples at source rate)",
            stats.decoded_audio_secs / stats.transcoded_files as f64,
            stats.decoded_samples / stats.transcoded_files
        );
    }
    println!("{:-<58}", "");
    println!("Source sample rates:");
    for (rate, count) in &stats.rate_histogram {
        println!("  {rate:>6} Hz : {count}");
    }
    if stats.other_rate_files > 0 {
        println!("  other    : {}", stats.other_rate_files);
    }
    println!("{:-<58}", "");

    // CPU-seconds summed across workers, so these total to roughly
    // `wall * threads`, not to `wall`.
    let stages = [
        ("open + probe", stats.open_probe_secs),
        ("decode", stats.decode_secs),
        ("resample", stats.resample_secs),
        ("encode", stats.encode_secs),
        ("write", stats.write_secs),
        ("copy (.opus)", stats.copy_secs),
    ];
    let accounted: f64 = stages.iter().map(|(_, secs)| secs).sum();
    println!("Per-stage CPU time (summed over all threads):");
    for (name, secs) in stages {
        let share = if accounted > 0.0 {
            secs / accounted * 100.0
        } else {
            0.0
        };
        println!("  {name:<14} {secs:>8.2} s  {share:>5.1}%");
    }
    println!("  {:<14} {accounted:>8.2} s", "total");
    println!(
        "  {:<14} {:>8.2} s  (thread-seconds available)",
        "unaccounted",
        wall * threads as f64 - accounted
    );
    println!("{:=<58}", "");

    for outcome in failures.iter().take(10) {
        println!(
            "FAILED {}: {}",
            outcome.id,
            outcome.error.as_deref().unwrap_or("(no reason)")
        );
    }
    if failures.len() > 10 {
        println!("... and {} more failures", failures.len() - 10);
    }
}
