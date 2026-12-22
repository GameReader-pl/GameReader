use serde::{Deserialize, Serialize};

/// Severity of a [`crate::HookMessage::Log`] line forwarded from the in-game runtime or a
/// plugin. Kept independent of `tracing` so the runtime can stay lean; the host maps these
/// onto `tracing` events when it pumps the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}
