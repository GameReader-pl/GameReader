//! Times `SubtitlesFile::find_by_text_fuzzy_with_score` against a real pack.
//!
//! ```text
//! cargo run --release -p gr-core --example fuzzy_scan_bench -- \
//!     <subtitles.json> <queries.json> [results.tsv]
//! ```
//!
//! `queries.json` is a JSON array of OCR readings (for example the `lines` of
//! a session log's `subtitle received` events). Each query is timed over
//! several runs; the optional `results.tsv` records `query → id, score` so two
//! builds can be diffed to prove the scan returns the same matches.

use std::fs::File;
use std::io::{BufReader, Write};
use std::time::Instant;

use gr_core::SubtitlesFile;

const THRESHOLD: f64 = 0.85;
const RUNS: usize = 5;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [pack, queries, rest @ ..] = args.as_slice() else {
        eprintln!("usage: fuzzy_scan_bench <subtitles.json> <queries.json> [results.tsv]");
        std::process::exit(2);
    };

    let load_start = Instant::now();
    let file = File::open(pack).expect("open subtitles.json");
    let subtitles = SubtitlesFile::from_reader(BufReader::new(file)).expect("parse subtitles");
    println!(
        "loaded {} entries in {:.0} ms",
        subtitles.entries.len(),
        load_start.elapsed().as_secs_f64() * 1000.0
    );

    let queries: Vec<String> =
        serde_json::from_reader(BufReader::new(File::open(queries).expect("open queries")))
            .expect("queries.json is a JSON array of strings");

    let mut per_query_ms: Vec<f64> = Vec::with_capacity(queries.len());
    let mut results = String::new();
    for query in &queries {
        let mut best_ms = f64::MAX;
        let mut outcome = String::from("-\t0");
        for _ in 0..RUNS {
            let started = Instant::now();
            let hit = subtitles.find_by_text_fuzzy_with_score(query, THRESHOLD);
            best_ms = best_ms.min(started.elapsed().as_secs_f64() * 1000.0);
            outcome = hit.map_or_else(
                || String::from("-\t0"),
                |(score, entry)| format!("{}\t{score:.6}", entry.id.as_str()),
            );
        }
        per_query_ms.push(best_ms);
        results.push_str(&format!("{query}\t{outcome}\n"));
    }

    let mut sorted = per_query_ms.clone();
    sorted.sort_by(f64::total_cmp);
    let pick = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
    let total: f64 = per_query_ms.iter().sum();
    println!(
        "{} queries: median {:.2} ms, p90 {:.2} ms, max {:.2} ms, total {:.0} ms",
        sorted.len(),
        pick(0.5),
        pick(0.9),
        pick(1.0),
        total
    );

    if let [out, ..] = rest {
        File::create(out)
            .and_then(|mut f| f.write_all(results.as_bytes()))
            .expect("write results");
    }
}
