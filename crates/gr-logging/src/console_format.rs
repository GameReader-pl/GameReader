//! Compact, high-contrast console event formatter for dev builds.
//!
//! `tracing_subscriber`'s built-in formatters hardcode the per-level colors
//! (DEBUG renders in a hard-to-read blue) with no public knob to change them.
//! This formatter prints one compact line per event —
//! `HH:MM:SS.mmm  LEVEL  target: message {fields}` — and colors the level for
//! readability on a dark terminal (DEBUG is bright cyan rather than blue).
//!
//! Colors are emitted only when the layer has ANSI enabled
//! ([`Writer::has_ansi_escapes`]); with ANSI off (e.g. redirected output) the
//! same line is written without escapes.

use std::fmt;

use time::format_description::FormatItem;
use time::macros::format_description;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";
const BOLD_RED: &str = "\x1b[1;91m";
const BOLD_YELLOW: &str = "\x1b[1;93m";
const GREEN: &str = "\x1b[92m";
const BOLD_CYAN: &str = "\x1b[1;96m";

/// `HH:MM:SS.mmm`, UTC. UTC avoids the `time` local-offset soundness guard that
/// fails once other threads exist (the app is multi-threaded well before logs).
const TIME_FORMAT: &[FormatItem<'_>] =
    format_description!("[hour]:[minute]:[second].[subsecond digits:3]");

/// ANSI color + fixed-width label for a level.
fn level_style(level: &Level) -> (&'static str, &'static str) {
    match *level {
        Level::ERROR => (BOLD_RED, "ERROR"),
        Level::WARN => (BOLD_YELLOW, "WARN"),
        Level::INFO => (GREEN, "INFO"),
        Level::DEBUG => (BOLD_CYAN, "DEBUG"),
        Level::TRACE => (DIM, "TRACE"),
    }
}

/// Custom [`FormatEvent`] for the dev console layer. See the module docs.
pub(crate) struct ConsoleFormat;

impl<S, N> FormatEvent<S, N> for ConsoleFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        let ansi = writer.has_ansi_escapes();

        // Timestamp (dimmed).
        let ts = time::OffsetDateTime::now_utc()
            .format(&TIME_FORMAT)
            .unwrap_or_default();
        if ansi {
            write!(writer, "{DIM}{ts}{RESET} ")?;
        } else {
            write!(writer, "{ts} ")?;
        }

        // Level, colored and padded to a fixed width so messages align.
        let (color, label) = level_style(meta.level());
        if ansi {
            write!(writer, "{color}{label:5}{RESET} ")?;
        } else {
            write!(writer, "{label:5} ")?;
        }

        // Target (dimmed) so the message stands out.
        if ansi {
            write!(writer, "{DIM}{}{RESET}: ", meta.target())?;
        } else {
            write!(writer, "{}: ", meta.target())?;
        }

        // Fields: DefaultFields renders the `message` field without a key,
        // followed by any structured `key=value` fields.
        ctx.format_fields(writer.by_ref(), event)?;

        writeln!(writer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::prelude::*;

    use super::*;

    #[derive(Clone)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn capture_one_event(ansi: bool, emit: impl FnOnce()) -> String {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let make_writer = {
            let buf = Arc::clone(&buf);
            move || SharedBuf(Arc::clone(&buf))
        };
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .event_format(ConsoleFormat)
                .with_writer(make_writer)
                .with_ansi(ansi),
        );

        tracing::subscriber::with_default(subscriber, emit);

        let captured = buf.lock().unwrap().clone();
        String::from_utf8(captured).expect("utf8 output")
    }

    #[test]
    fn level_style_maps_every_level_to_a_fixed_label() {
        assert_eq!(level_style(&Level::ERROR).1, "ERROR");
        assert_eq!(level_style(&Level::WARN).1, "WARN");
        assert_eq!(level_style(&Level::INFO).1, "INFO");
        assert_eq!(level_style(&Level::DEBUG).1, "DEBUG");
        assert_eq!(level_style(&Level::TRACE).1, "TRACE");
    }

    #[test]
    fn without_ansi_the_line_has_no_escape_codes() {
        let output = capture_one_event(false, || {
            tracing::info!(count = 1, "hello world");
        });

        assert!(output.contains("INFO "), "got: {output:?}");
        assert!(output.contains("hello world"), "got: {output:?}");
        assert!(output.contains("count=1"), "got: {output:?}");
        assert!(!output.contains('\x1b'), "got: {output:?}");
    }

    #[test]
    fn with_ansi_the_line_carries_color_escapes() {
        let output = capture_one_event(true, || {
            tracing::error!("boom");
        });

        assert!(output.contains('\x1b'), "got: {output:?}");
        assert!(output.contains("ERROR"), "got: {output:?}");
        assert!(output.contains("boom"), "got: {output:?}");
    }

    #[test]
    fn target_is_printed_before_the_message() {
        let output = capture_one_event(false, || {
            tracing::warn!("careful");
        });

        let target_pos = output.find(module_path!()).expect("target present");
        let message_pos = output.find("careful").expect("message present");
        assert!(target_pos < message_pos, "got: {output:?}");
    }
}
