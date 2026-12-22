//! Structured logging adapter for GameReader 2.0.
//!
//! This crate is the logging *adapter*: the `tracing` facade is the port that
//! domain crates emit against, while this crate installs the subscriber
//! (JSON file + dev console) and owns the cross-cutting infrastructure —
//! runtime-reloadable level filtering, crash capture, and log retention.
//!
//! Wiring lives in the composition root (`gr-tauri`), which calls [`init`] and
//! [`install_panic_hook`] during app setup.

mod console_format;
mod crash;
mod filter;
mod retention;
mod session_writer;
mod transcript;

use std::path::PathBuf;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::FilterFn;
use tracing_subscriber::prelude::*;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, reload, EnvFilter, Registry};

use console_format::ConsoleFormat;
use session_writer::SessionLayer;

pub use crash::install_panic_hook;
pub use session_writer::{SessionLogGuard, SessionLogs};
pub use transcript::TRANSCRIPT_TARGET;

/// Configuration for the logging subsystem.
#[derive(Debug, Clone)]
pub struct LogConfig {
    /// Directory where log and crash files are written (per-OS app log dir).
    pub log_dir: PathBuf,
    /// Directory under which per-session log folders are created
    /// (`<sessions_dir>/<session-id>/session-<id>.log.jsonl`). Swept on init
    /// using the same retention window as the global log.
    pub sessions_dir: PathBuf,
    /// `true` for local debug builds; gates `TRACE` and the console layer.
    pub is_dev_build: bool,
    /// Initial value of the developer-mode setting; gates `DEBUG`/`TRACE`.
    pub developer_mode: bool,
    /// Maximum age (in days) of log/crash files kept on disk.
    pub retention_days: u16,
}

type FilterHandle = reload::Handle<EnvFilter, Registry>;

/// Handle for changing the active log level at runtime. Cloneable so it can be
/// stored in app state and shared with command handlers.
#[derive(Debug, Clone)]
pub struct LogReloadHandle {
    handle: FilterHandle,
    is_dev_build: bool,
}

impl LogReloadHandle {
    /// Recomputes the filter for the new developer-mode value and swaps it in
    /// live. Used when the user toggles developer mode in settings.
    pub fn set_developer_mode(&self, developer_mode: bool) {
        let filter = filter::build_env_filter(self.is_dev_build, developer_mode);
        if let Err(err) = self.handle.reload(filter) {
            // The subscriber is already torn down or poisoned; nothing useful to
            // log through it, so fall back to stderr.
            eprintln!("gr-logging: failed to reload log filter: {err}");
        }
    }
}

/// Guards and handles returned by [`init`]. The whole value must be kept alive
/// for the lifetime of the app: dropping it flushes and stops the background
/// writer, so store it in app state.
pub struct LogHandles {
    _file_guard: WorkerGuard,
    /// Handle for runtime log-level changes.
    pub reload: LogReloadHandle,
    /// Shared registry for per-session JSONL writers. Clone the handle and
    /// pass it to `GameSession::start` so it can register a writer for the
    /// session's lifetime.
    pub session_logs: SessionLogs,
}

impl std::fmt::Debug for LogHandles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogHandles")
            .field("session_logs", &self.session_logs)
            .finish_non_exhaustive()
    }
}

/// Initializes the global tracing subscriber.
///
/// Builds a layered subscriber: a JSON layer writing to a daily-rolling file
/// via a non-blocking writer, plus (in dev builds) a pretty ANSI console layer.
/// Both are gated by a reloadable [`EnvFilter`]. Old files are swept first.
///
/// Must be called exactly once, early in app startup.
pub fn init(cfg: LogConfig) -> LogHandles {
    retention::sweep_old_logs(&cfg.log_dir, cfg.retention_days);
    retention::sweep_old_session_dirs(&cfg.sessions_dir, cfg.retention_days);

    let file_appender = tracing_appender::rolling::daily(&cfg.log_dir, "gamereader.log");
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);

    let env_filter = filter::build_env_filter(cfg.is_dev_build, cfg.developer_mode);
    let (filter_layer, handle) = reload::Layer::new(env_filter);

    let file_layer = fmt::layer()
        .json()
        .with_writer(file_writer)
        .with_current_span(true)
        .with_span_list(false)
        .with_file(false)
        .with_line_number(false)
        .with_filter(FilterFn::new(|meta| {
            transcript::is_global_log_event(meta.target())
        }));

    let session_logs = SessionLogs::new();
    let session_layer = SessionLayer::new(session_logs.clone());

    let registry = Registry::default()
        .with(filter_layer)
        .with(session_layer)
        .with(file_layer);

    // `try_init` rather than `init`: the `tracing-log` feature on
    // `tracing-subscriber` will internally call `tracing_log::LogTracer::init`,
    // which panics if `log::set_logger` was already taken (e.g. another
    // library installed a `log` impl first, or a test harness initialized
    // tracing twice). Surface that as a structured warning so the app keeps
    // starting — losing the log→tracing bridge is recoverable.
    let init_result = if cfg.is_dev_build {
        // Console shows only this app's crates (all share the `gr_` target
        // prefix); external crates like `symphonia_*` still reach the JSON file
        // layer, which keeps the global filter for crash diagnosis.
        let app_only = FilterFn::new(|meta| meta.target().starts_with("gr_"));
        let console_layer = fmt::layer()
            .event_format(ConsoleFormat)
            .with_ansi(true)
            .with_filter(app_only);
        registry.with(console_layer).try_init()
    } else {
        registry.try_init()
    };

    if let Err(error) = init_result {
        eprintln!(
            "gr-logging: failed to install global tracing subscriber: {error} \
             (a previous subscriber or log facade may be active; \
             the per-session JSONL file will still be written, but the \
             global log file and console layer may not work)"
        );
    }

    LogHandles {
        _file_guard: guard,
        reload: LogReloadHandle {
            handle,
            is_dev_build: cfg.is_dev_build,
        },
        session_logs,
    }
}
