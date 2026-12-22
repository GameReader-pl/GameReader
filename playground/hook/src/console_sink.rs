use std::io::{self, Write};

use gr_core::{DetectedSubtitle, DetectionSink};

pub(crate) struct ConsoleSink;

impl DetectionSink for ConsoleSink {
    fn emit(&self, detected: DetectedSubtitle) {
        // Keep stdout usable for piping to a file. Diagnostics go to stderr.
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{}", detected.text);
        let _ = stdout.flush();
    }
}
