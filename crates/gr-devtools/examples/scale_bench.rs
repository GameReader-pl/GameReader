//! Wall-clock benchmark for the wizard's Budowa (Build) step at the scale
//! the tool is actually aimed at: a pack of ~150k clips.
//!
//! ```text
//! cargo run -p gr-devtools --release --example scale_bench -- 150000
//! ```
//!
//! Builds a synthetic pack folder under the OS temp dir (reused across
//! runs — delete `gr-scale-pack-<n>` to regenerate) and times
//! [`build_pack_from_dir`] twice, warm.
//!
//! The clips are *not* decodable Opus; this measures the zip/stream/hash
//! path, whose cost scales with entry count rather than clip content.
//! For the transcode side see `transcode_bench.rs`.

use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use gr_devtools::{build_pack_from_dir, write_pack_subtitles, SubtitleEntryDto};

/// Bytes per synthetic clip. Small on purpose: at 150k entries the
/// per-*file* overhead is what dominates, and that is exactly what this
/// benchmark exists to keep an eye on.
const CLIP_BYTES: usize = 8 * 1024;

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(150_000);
    let root = std::env::temp_dir().join(format!("gr-scale-pack-{n}"));
    let audio = root.join("audio");

    std::fs::create_dir_all(&audio).expect("create fixture audio dir");
    std::fs::write(
        root.join("manifest.json"),
        br#"{"id":"11111111-1111-4111-8111-111111111111","name":"Bench","version":"1.0.0","author":"bench","tts_engine":"x","locale":"pl-PL"}"#,
    )
    .expect("write fixture manifest");
    std::fs::write(root.join("preset.json"), br#"{"rois":[]}"#).expect("write fixture preset");

    let existing = std::fs::read_dir(&audio).map(Iterator::count).unwrap_or(0);
    if existing < n {
        let start = Instant::now();
        let blob = vec![0x4Fu8; CLIP_BYTES];
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let id = format!("subtitle_{:07}", i + 1);
            let mut file =
                std::fs::File::create(audio.join(format!("{id}.opus"))).expect("create clip");
            file.write_all(&blob).expect("write clip");
            entries.push(SubtitleEntryDto {
                id,
                text: format!("linia {i}"),
                texts: Default::default(),
            });
        }
        write_pack_subtitles(&root, &entries).expect("write fixture subtitles");
        println!("fixture: {n} clips created in {:?}", start.elapsed());
    } else {
        println!("fixture: reusing {}", root.display());
    }

    let out = std::env::temp_dir().join(format!("gr-scale-{n}.zip"));
    for run in 0..2 {
        let _ = std::fs::remove_file(&out);
        let ticks = AtomicU32::new(0);
        let start = Instant::now();
        let result = build_pack_from_dir(&root, &out, &|_, _, _, _| {
            ticks.fetch_add(1, Ordering::Relaxed);
        });
        match result {
            Ok(output) => println!(
                "build #{run}: {:?}  ({:.1} MB out, {} progress ticks)",
                start.elapsed(),
                output.file_size_bytes as f64 / 1e6,
                ticks.load(Ordering::Relaxed)
            ),
            Err(error) => println!("build #{run} FAILED after {:?}: {error}", start.elapsed()),
        }
    }
    let _ = std::fs::remove_file(&out);
}
