use serde::Deserialize;
use specta::Type;

/// Severity for a log event forwarded from the frontend. Mirrors the five
/// `tracing` levels so frontend logs land in the same pipeline as backend logs.
#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

/// Receives a log event from the Svelte frontend and re-emits it through
/// `tracing` so it is filtered and persisted exactly like backend logs.
///
/// `target` is the frontend module/area (carried as a field, since `tracing`
/// metadata targets must be static); `fields` is optional pre-serialized JSON.
#[tauri::command]
#[specta::specta]
pub fn log_event(level: LogLevel, target: String, message: String, fields: Option<String>) {
    let fields = fields.unwrap_or_default();
    match level {
        LogLevel::Trace => {
            tracing::trace!(source = "frontend", fe_target = %target, fields = %fields, "{message}");
        }
        LogLevel::Debug => {
            tracing::debug!(source = "frontend", fe_target = %target, fields = %fields, "{message}");
        }
        LogLevel::Info => {
            tracing::info!(source = "frontend", fe_target = %target, fields = %fields, "{message}");
        }
        LogLevel::Warn => {
            tracing::warn!(source = "frontend", fe_target = %target, fields = %fields, "{message}");
        }
        LogLevel::Error => {
            tracing::error!(source = "frontend", fe_target = %target, fields = %fields, "{message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercises every `LogLevel` branch. There is no subscriber installed in
    /// the test process, so these calls are no-ops beyond the internal
    /// `tracing` filtering — the point is that none of the five branches
    /// panics and each one is reached, both with and without `fields`.
    #[test]
    fn log_event_handles_every_level_with_and_without_fields() {
        for level in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ] {
            log_event(level, "frontend::test".to_owned(), "hello".to_owned(), None);
            log_event(
                level,
                "frontend::test".to_owned(),
                "hello".to_owned(),
                Some(r#"{"a":1}"#.to_owned()),
            );
        }
    }
}
