//! Play a single opus clip through the real `StretchSource` + default output
//! device — the same decode/time-stretch path the engine uses. Handy
//! for verifying audio output end-to-end without launching the whole app.
//!
//! Run: cargo run -p gr-audio --example probe -- <path-to.opus> [tempo]

use std::time::Duration;

use gr_audio::{decode_clip, PcmClip, StretchSource};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: probe <path.opus> [tempo]");
    let tempo: f32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);

    let bytes = std::fs::read(&path).expect("read file");
    println!("read {} bytes from {path}", bytes.len());
    let clip = decode_clip(bytes).expect("decode produced no samples");
    let peak = clip.samples.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    println!(
        "normalized: {} frames (~{:.2}s), {} samples, peak={peak:.3}",
        clip.frames(),
        clip.frames() as f32 / 48_000.0,
        clip.samples.len()
    );

    let stream = rodio::DeviceSinkBuilder::open_default_sink().expect("open default sink");
    let (source, handle) = StretchSource::new(1.0, 8);
    stream.mixer().add(source);
    handle
        .try_enqueue(PcmClip {
            samples: clip.samples,
            speed: tempo,
        })
        .expect("enqueue");
    println!(
        "playing at tempo {tempo}×; backlog={:.2}s",
        handle.backlog_secs()
    );

    // Play until the queue drains (plus a margin), or 20s cap.
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(100));
        if handle.backlog_secs() == 0.0 && !handle.is_active() {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    println!("done");
}
