use serde::{Deserialize, Serialize};

use crate::LogLevel;

/// A message streamed from the in-game runtime back to the host over the named pipe.
///
/// Encoded as newline-delimited JSON: each message is one `serde_json` object followed by
/// `\n` (see [`HookMessage::encode_line`] / [`HookMessage::decode_line`]). Internally
/// tagged so the wire form stays readable and forward-compatible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum HookMessage {
    /// Bootstrap config the host sends to the runtime as the **first** line after the
    /// runtime connects, replacing the old temp-file handoff. `plugin_dll_path` is an
    /// absolute path (in the target process's filesystem view) of the per-game plugin DLL
    /// to load; `label` is the voice pack's name, echoed back for log correlation. The
    /// pipe name itself is not carried here — both sides derive it from the pid via
    /// [`crate::pipe_name`].
    Init {
        plugin_dll_path: String,
        label: String,
    },
    /// The runtime connected and the plugin installed its hooks successfully.
    Ready,
    /// A subtitle the plugin extracted from the game. `confidence` is `1.0` for exact hook
    /// reads; `game` echoes the targeted game id; `timestamp_ms` is the runtime's capture
    /// time (epoch millis) when available.
    Subtitle {
        text: String,
        confidence: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        game: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timestamp_ms: Option<u64>,
    },
    /// Diagnostic line from the runtime or plugin; the host re-emits it via `tracing`.
    Log { level: LogLevel, message: String },
    /// A non-fatal error the runtime wants surfaced to the host.
    Error { message: String },
}

impl HookMessage {
    /// Encodes the message as a single newline-terminated JSON line for the pipe.
    pub fn encode_line(&self) -> Result<String, serde_json::Error> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }

    /// Decodes one line (without the trailing newline) produced by
    /// [`HookMessage::encode_line`].
    pub fn decode_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim_end_matches(['\r', '\n']))
    }
}

#[cfg(test)]
mod tests {
    use super::HookMessage;
    use crate::LogLevel;

    #[test]
    fn subtitle_round_trips_through_a_line() {
        let msg = HookMessage::Subtitle {
            text: "Hello, world".to_owned(),
            confidence: 1.0,
            game: Some("red-dead-redemption-2".to_owned()),
            timestamp_ms: Some(123_456),
        };
        let line = msg.encode_line().expect("encode");
        assert!(line.ends_with('\n'));
        assert_eq!(HookMessage::decode_line(&line).expect("decode"), msg);
    }

    #[test]
    fn optional_fields_are_omitted_then_default_back() {
        let msg = HookMessage::Subtitle {
            text: "bare".to_owned(),
            confidence: 0.5,
            game: None,
            timestamp_ms: None,
        };
        let line = msg.encode_line().expect("encode");
        assert!(!line.contains("game"));
        assert!(!line.contains("timestamp_ms"));
        assert_eq!(HookMessage::decode_line(&line).expect("decode"), msg);
    }

    #[test]
    fn log_and_ready_and_error_round_trip() {
        for msg in [
            HookMessage::Init {
                plugin_dll_path: r"C:\Temp\gr_hook\rdr2_plugin_x64.dll".to_owned(),
                label: "Red Dead Redemption 2".to_owned(),
            },
            HookMessage::Ready,
            HookMessage::Log {
                level: LogLevel::Warn,
                message: "pattern not found yet, retrying".to_owned(),
            },
            HookMessage::Error {
                message: "plugin install failed".to_owned(),
            },
        ] {
            let line = msg.encode_line().expect("encode");
            assert_eq!(HookMessage::decode_line(&line).expect("decode"), msg);
        }
    }
}
