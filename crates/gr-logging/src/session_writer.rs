//! Per-session JSONL log writer.
//!
//! Each running `GameSession` mints a [`SessionId`](gr_core::SessionId) and
//! registers a writer here. The writer is a `tracing` [`Layer`] that watches
//! every event emitted anywhere in the process and routes the event to the
//! session's log file when the event's current span (or any ancestor) carries
//! a `session_id` field matching a registered session. The global file layer
//! still receives the event — the per-session file is a fan-out, not a
//! replacement.
//!
//! The fan-out is keyed by a `session_id` field on the session span:
//! `info_span!("session", session_id = %session_id, ...)` so any `tracing`
//! event emitted inside the future `.instrument(span)` (or any of its
//! descendants) inherits the field and is captured here.
//!
//! File format: one JSON object per line (newline-terminated).
//!
//! - `timestamp` — RFC 3339, UTC.
//! - `level` — `"DEBUG"`, `"INFO"`, `"WARN"`, `"ERROR"`, `"TRACE"`.
//! - `target` — the emitting module path.
//! - `message` — the static `tracing` message string (the first argument).
//! - `fields` — every other structured field, stringified via `Debug`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use time::format_description::FormatItem;
use time::macros::format_description;
use tracing::field::Visit;
use tracing::{Event, Subscriber};
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::{LookupSpan, Scope};
use tracing_subscriber::Layer;
use uuid::Uuid;

const SESSION_FIELD: &str = "session_id";

const TS_FORMAT: &[FormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");

/// Internal slot for one registered session writer.
struct SessionEntry {
    /// The non-blocking writer that owns the file handle and the background
    /// worker thread. Dropping it flushes the file.
    file: NonBlocking,
    /// Absolute path on disk — copied into the guard so the composition root
    /// can publish it to the UI without touching the writer map.
    #[allow(dead_code)]
    path: PathBuf,
}

/// Shared registry of active session writers. Held inside
/// [`LogHandles`](crate::LogHandles) so the composition root can register
/// writers while the subscriber is alive.
#[derive(Clone)]
pub struct SessionLogs {
    inner: Arc<Mutex<HashMap<Uuid, SessionEntry>>>,
}

impl std::fmt::Debug for SessionLogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionLogs")
            .field("entries", &self.inner.lock().map(|m| m.len()).unwrap_or(0))
            .finish()
    }
}

impl SessionLogs {
    /// Builds the shared registry. Not part of the public API — only
    /// [`init`](crate::init) constructs this.
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Opens `<dir>/session-<id>.log.jsonl` for `session_id` and registers a
    /// writer. Files are line-buffered (each event writes one line) and
    /// flushed on guard drop. The directory is created if missing.
    pub fn register(&self, dir: &Path, session_id: Uuid) -> std::io::Result<SessionLogGuard> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("session-{session_id}.log.jsonl"));
        let file = File::create(&path)?;
        let (non_blocking, worker) = tracing_appender::non_blocking(file);

        let mut map = self
            .inner
            .lock()
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        map.insert(
            session_id,
            SessionEntry {
                file: non_blocking,
                path: path.clone(),
            },
        );

        Ok(SessionLogGuard {
            id: session_id,
            path,
            inner: Arc::clone(&self.inner),
            _worker: worker,
        })
    }

    /// Looks up the file path for a registered session. Returns `None` if the
    /// session has ended or was never registered.
    #[allow(dead_code)]
    pub fn log_path(&self, session_id: Uuid) -> Option<PathBuf> {
        self.inner
            .lock()
            .ok()?
            .get(&session_id)
            .map(|e| e.path.clone())
    }
}

/// Drop handle for a per-session writer. Dropping it removes the entry from
/// the shared registry and flushes the background worker via the inner
/// [`WorkerGuard`]. The composition root stores the guard on the
/// `GameSession` so the file is finalised the moment the session ends.
pub struct SessionLogGuard {
    id: Uuid,
    path: PathBuf,
    inner: Arc<Mutex<HashMap<Uuid, SessionEntry>>>,
    _worker: WorkerGuard,
}

impl std::fmt::Debug for SessionLogGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionLogGuard")
            .field("id", &self.id)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl SessionLogGuard {
    /// Absolute path of the JSONL file backing this session.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Underlying session id (UUID form).
    pub fn id(&self) -> Uuid {
        self.id
    }
}

impl Drop for SessionLogGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(&self.id);
        }
    }
}

/// `tracing` layer that forwards every event into the per-session file whose
/// `session_id` matches the event's current span. Events outside any session
/// span are skipped.
pub struct SessionLayer {
    logs: SessionLogs,
}

impl SessionLayer {
    /// Builds a new layer. The returned layer is stateless after construction
    /// and routes events through the shared [`SessionLogs`] registry.
    pub fn new(logs: SessionLogs) -> Self {
        Self { logs }
    }
}

/// Cached `session_id` for one span, populated by [`SessionLayer::on_new_span`]
/// and stored in the span's extension storage.
#[derive(Default)]
struct SpanSessionId(Option<Uuid>);

impl<S> Layer<S> for SessionLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: Context<'_, S>,
    ) {
        let span = ctx
            .span(id)
            .expect("span exists immediately after creation");
        let mut visitor = SessionIdVisitor::default();
        attrs.record(&mut visitor);
        if visitor.0.is_some() {
            span.extensions_mut().insert(SpanSessionId(visitor.0));
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let Some(session_id) = current_session_id(ctx.event_scope(event)) else {
            return;
        };
        // Clone the writer out and drop the lock before serializing — the
        // JSON encode is the expensive part (String allocation + per-field
        // writes) and holding a process-global mutex across it serializes
        // every session-scoped event in the process onto one another.
        // `NonBlocking` is a cheap handle around a channel sender, so the
        // clone itself is not the cost being avoided.
        let file = {
            let Ok(map) = self.logs.inner.lock() else {
                return;
            };
            let Some(entry) = map.get(&session_id) else {
                return;
            };
            entry.file.clone()
        };

        let mut line = String::with_capacity(256);
        write_event_json(&mut line, event).expect("writing to String is infallible");
        line.push('\n');
        let mut writer = file.make_writer();
        let _ = writer.write_all(line.as_bytes());
    }
}

/// Walks the current span scope and returns the first `session_id` field it
/// finds. Returns `None` if the event was emitted outside any session span.
fn current_session_id<S>(scope: Option<Scope<'_, S>>) -> Option<Uuid>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let scope = scope?;
    for span in scope.from_root() {
        let extensions = span.extensions();
        if let Some(stored) = extensions.get::<SpanSessionId>() {
            if stored.0.is_some() {
                return stored.0;
            }
        }
    }
    None
}

/// Visitor that captures the `session_id` field from a span.
#[derive(Default)]
struct SessionIdVisitor(Option<Uuid>);

impl Visit for SessionIdVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == SESSION_FIELD && self.0.is_none() {
            if let Ok(uuid) = parse_uuid_candidate(&format!("{value:?}")) {
                self.0 = Some(uuid);
            }
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == SESSION_FIELD && self.0.is_none() {
            if let Ok(uuid) = parse_uuid_candidate(value) {
                self.0 = Some(uuid);
            }
        }
    }
}

/// Tries to parse a UUID from a candidate string. Accepts the hyphenated form
/// directly; falls back to scanning for any 36-char hyphenated run when the
/// candidate is wrapped in a `Debug` formatter (e.g. `Uuid("12345678-...")`
/// or any `format_args!` output that quoted the value).
fn parse_uuid_candidate(raw: &str) -> Result<Uuid, uuid::Error> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if let Ok(uuid) = Uuid::parse_str(trimmed) {
        return Ok(uuid);
    }
    for window in trimmed.as_bytes().windows(36) {
        let candidate = std::str::from_utf8(window).unwrap_or("");
        if let Ok(uuid) = Uuid::parse_str(candidate) {
            return Ok(uuid);
        }
    }
    Uuid::parse_str(trimmed)
}

/// Visitor that captures every field on an event into a JSON object.
#[derive(Default)]
struct EventVisitor {
    fields: serde_json::Map<String, Value>,
    message: Option<String>,
}

impl Visit for EventVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let formatted = format!("{value:?}");
        write_field(&mut self.fields, &mut self.message, field.name(), formatted);
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        write_field(
            &mut self.fields,
            &mut self.message,
            field.name(),
            value.to_string(),
        );
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_f64(&mut self, field: &tracing::field::Field, value: f64) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        self.fields
            .insert(field.name().to_string(), Value::from(value));
    }
}

fn write_field(
    fields: &mut serde_json::Map<String, Value>,
    message: &mut Option<String>,
    name: &str,
    raw: String,
) {
    if name == "message" {
        if message.is_none() {
            *message = Some(raw);
        }
    } else {
        fields.insert(name.to_string(), Value::String(raw));
    }
}

fn write_event_json(buf: &mut String, event: &Event<'_>) -> std::fmt::Result {
    let meta = event.metadata();
    let mut visitor = EventVisitor::default();
    event.record(&mut visitor);

    let ts = time::OffsetDateTime::now_utc()
        .format(&TS_FORMAT)
        .unwrap_or_default();

    let payload = json!({
        "timestamp": ts,
        "level": meta.level().to_string(),
        "target": meta.target(),
        "message": visitor.message.unwrap_or_default(),
        "fields": Value::Object(visitor.fields),
    });
    write!(buf, "{payload}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    fn read_lines(path: &Path) -> Vec<String> {
        let raw = std::fs::read_to_string(path).unwrap();
        raw.lines().map(|s| s.to_string()).collect()
    }

    #[test]
    fn routes_events_with_matching_session_id() {
        let dir = tempfile::tempdir().unwrap();
        let logs = SessionLogs::new();
        let id = Uuid::new_v4();
        let path = dir.path().join(format!("session-{id}.log.jsonl"));
        let guard = logs.register(dir.path(), id).unwrap();

        let subscriber = tracing_subscriber::registry()
            .with(SessionLayer::new(logs.clone()))
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::sink));
        let _default = subscriber.set_default();

        let span = tracing::info_span!("session", session_id = %id);
        let _enter = span.enter();
        tracing::info!(subtitle = "hello", "detected subtitle");
        tracing::warn!(reason = "missing", "lookup failed");

        drop(_enter);
        drop(span);
        drop(_default);
        drop(guard);

        let lines = read_lines(&path);
        assert_eq!(lines.len(), 2, "expected two log lines, got {lines:?}");

        let first: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(first["level"], "INFO");
        assert_eq!(first["message"], "detected subtitle");
        assert_eq!(first["fields"]["subtitle"], "hello");

        let second: Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(second["level"], "WARN");
        assert_eq!(second["message"], "lookup failed");
        assert_eq!(second["fields"]["reason"], "missing");
    }

    #[test]
    fn skips_events_outside_session_span() {
        let dir = tempfile::tempdir().unwrap();
        let logs = SessionLogs::new();
        let id = Uuid::new_v4();
        let path = dir.path().join(format!("session-{id}.log.jsonl"));
        let guard = logs.register(dir.path(), id).unwrap();

        let subscriber = tracing_subscriber::registry()
            .with(SessionLayer::new(logs.clone()))
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::sink));
        let _default = subscriber.set_default();

        tracing::info!("outside any span");

        drop(_default);
        drop(guard);

        assert!(read_lines(&path).is_empty());
    }

    #[test]
    fn file_removed_from_registry_when_guard_drops() {
        let dir = tempfile::tempdir().unwrap();
        let logs = SessionLogs::new();
        let id = Uuid::new_v4();
        assert!(logs.log_path(id).is_none());
        let _guard = logs.register(dir.path(), id).unwrap();
        assert!(logs.log_path(id).is_some());
        drop(_guard);
        assert!(logs.log_path(id).is_none());
    }
}
