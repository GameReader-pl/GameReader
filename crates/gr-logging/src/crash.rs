//! Crash capture: a panic hook that writes a standalone crash report.
//!
//! The report is written with synchronous `std::fs` IO (independent of the
//! async, non-blocking log appender) so it survives even when the process is
//! about to abort and buffered log lines would otherwise be lost.

use std::backtrace::Backtrace;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};

use time::macros::format_description;
use time::OffsetDateTime;

/// Installs a panic hook that writes a `crash-<timestamp>.log` report and emits
/// an `ERROR` tracing event, then delegates to the previously-installed hook.
pub fn install_panic_hook(log_dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = build_report(info);
        write_crash_file(&log_dir, &report);
        tracing::error!(crash = true, "application panicked:\n{report}");
        previous(info);
    }));
}

/// Renders a human-readable crash report including backtrace.
fn build_report(info: &PanicHookInfo<'_>) -> String {
    let backtrace = Backtrace::force_capture();
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("<unnamed>");
    let location = info
        .location()
        .map_or_else(|| "<unknown>".to_owned(), ToString::to_string);
    let message = panic_message(info);
    let version = env!("CARGO_PKG_VERSION");

    format!(
        "GameReader crash report\n\
         timestamp: {timestamp}\n\
         version:   {version}\n\
         thread:    {thread_name}\n\
         location:  {location}\n\
         message:   {message}\n\n\
         backtrace:\n{backtrace}\n",
        timestamp = timestamp(),
    )
}

fn write_crash_file(log_dir: &Path, report: &str) {
    let _ = std::fs::create_dir_all(log_dir);
    let path = log_dir.join(format!("crash-{}.log", timestamp_compact()));
    if let Ok(mut file) = std::fs::File::create(&path) {
        let _ = file.write_all(report.as_bytes());
        let _ = file.flush();
    }
}

fn panic_message(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

fn timestamp() -> String {
    let fmt = format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    now().format(&fmt).unwrap_or_else(|_| "unknown".to_owned())
}

fn timestamp_compact() -> String {
    let fmt = format_description!("[year][month][day]-[hour][minute][second]");
    now().format(&fmt).unwrap_or_else(|_| "unknown".to_owned())
}
