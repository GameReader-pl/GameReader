use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use gr_core::SessionId;
use serde::Deserialize;
use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::error::command_error;

/// One parsed JSONL line from a per-session log file, shaped for the
/// structured log viewer in the UI.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// RFC 3339 timestamp from the JSONL line (UTC).
    pub ts: String,
    /// `tracing` level rendered as `"DEBUG"`, `"INFO"`, `"WARN"`, `"ERROR"`,
    /// or `"TRACE"`.
    pub level: String,
    /// Emitting module path (e.g. `gr_session::game_session`).
    pub target: String,
    /// Static `tracing` message string.
    pub message: String,
    /// Structured fields recorded alongside the event. Values are rendered as
    /// their `Debug` string, since the JSONL form stores them as plain strings.
    /// Sorted by name so every re-read of the tail lists them in the same
    /// order; an expanded row in the session log must not reshuffle.
    pub fields: BTreeMap<String, String>,
}

/// Optional parameters for [`read_session_log`].
#[derive(Debug, Clone, Default, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadSessionLogArgs {
    /// Maximum number of lines to return, taken from the tail of the file.
    /// `None` (default) returns the whole file.
    pub tail_lines: Option<u32>,
}

const DEFAULT_TAIL_LINES: u32 = 500;
const MAX_TAIL_LINES: u32 = 5_000;
const MAX_LINE_BYTES: usize = 64 * 1024;
/// Block size for the backwards scan in [`read_lines`]. Also the read-ahead
/// unit for the forward pass once the tail start position is found.
const READ_BLOCK_BYTES: usize = 64 * 1024;

/// Reads the JSONL log file for the given session, returning up to
/// `tail_lines` lines from the tail (default 500, capped at 5 000). Unparseable
/// lines are returned as plain `Error { line }` rows so the viewer still
/// surfaces the raw record.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, session_id))]
pub async fn read_session_log(
    app: AppHandle,
    session_id: SessionId,
    args: Option<ReadSessionLogArgs>,
) -> Result<Vec<LogLine>, String> {
    let tail = args
        .and_then(|a| a.tail_lines)
        .unwrap_or(DEFAULT_TAIL_LINES)
        .min(MAX_TAIL_LINES);

    let path = session_log_path(&app, session_id)?;
    let lines = read_lines(&path, tail).map_err(command_error)?;
    Ok(lines.into_iter().map(parse_line).collect())
}

/// Opens the session log file in the OS file manager via `tauri-plugin-opener`.
/// The platform contract is the same as the `OpenerExt::open_path` call used
/// by the regular "open in folder" UI affordances.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(app, session_id))]
pub async fn open_session_log_in_explorer(
    app: AppHandle,
    session_id: SessionId,
) -> Result<(), String> {
    let path = session_log_path(&app, session_id)?;
    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("failed to open session log: {e}"))
}

/// Resolves the canonical file path for a session's JSONL log. Rejects any
/// session id whose resolved path escapes the sessions directory (no path
/// traversal).
fn session_log_path(app: &AppHandle, session_id: SessionId) -> Result<PathBuf, String> {
    let dir = crate::app_storage::of(app).sessions_dir();
    let file_name = format!("session-{}.log.jsonl", session_id);
    let path = dir.join(&file_name);
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("session log not available: {e}"))?;
    let canonical_dir = dir
        .canonicalize()
        .map_err(|e| format!("sessions dir not available: {e}"))?;
    if !canonical.starts_with(&canonical_dir) {
        return Err("session log path escapes sessions directory".to_owned());
    }
    Ok(canonical)
}

/// Reads up to `tail` lines from the tail of the file, without reading the
/// rest of it: seeks to EOF and scans backwards in fixed-size blocks to find
/// the byte offset `tail` newlines back, then reads forward from there.
/// Each line is capped at [`MAX_LINE_BYTES`] — anything longer is truncated
/// (at a UTF-8 boundary) so a single malformed line cannot exhaust memory.
fn read_lines(path: &Path, tail: u32) -> std::io::Result<Vec<String>> {
    read_lines_from(File::open(path)?, tail, READ_BLOCK_BYTES)
}

fn read_lines_from(mut file: File, tail: u32, block_size: usize) -> std::io::Result<Vec<String>> {
    let tail = tail as usize;
    let file_len = file.metadata()?.len();
    if file_len == 0 || tail == 0 {
        return Ok(Vec::new());
    }

    let mut newlines_needed = tail;
    let mut pos = file_len;
    let mut block = vec![0u8; block_size];

    while pos > 0 && newlines_needed > 0 {
        let read_size = block_size.min(pos as usize);
        pos -= read_size as u64;
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut block[..read_size])?;

        for i in (0..read_size).rev() {
            if block[i] != b'\n' {
                continue;
            }
            let file_offset = pos + i as u64;
            if file_offset == file_len - 1 {
                // The file's own trailing newline is a terminator, not a
                // separator between two lines — matches BufRead::lines().
                continue;
            }
            newlines_needed -= 1;
            if newlines_needed == 0 {
                pos = file_offset + 1;
                break;
            }
        }
    }

    file.seek(SeekFrom::Start(pos))?;
    let mut reader = BufReader::with_capacity(block_size, file);
    let mut out = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.ends_with('\n') {
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
        }
        if line.len() > MAX_LINE_BYTES {
            tracing::warn!(len = line.len(), "truncating oversized log line");
            let mut cut = MAX_LINE_BYTES;
            while cut > 0 && !line.is_char_boundary(cut) {
                cut -= 1;
            }
            line.truncate(cut);
        }
        out.push(std::mem::take(&mut line));
    }
    Ok(out)
}

fn parse_line(line: String) -> LogLine {
    match serde_json::from_str::<serde_json::Value>(&line) {
        Ok(value) => LogLine {
            ts: value
                .get("timestamp")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
            level: value
                .get("level")
                .and_then(|v| v.as_str())
                .unwrap_or("INFO")
                .to_owned(),
            target: value
                .get("target")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
            message: value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
            fields: parse_fields(value.get("fields")),
        },
        Err(_) => LogLine {
            ts: String::new(),
            level: "ERROR".to_owned(),
            target: "gr_logging::session_writer".to_owned(),
            message: format!("(unparseable) {line}"),
            fields: BTreeMap::new(),
        },
    }
}

fn parse_fields(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    let Some(object) = value.and_then(|v| v.as_object()) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (key, value) in object {
        out.insert(
            key.clone(),
            match value {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn parse_line_extracts_fields() {
        let raw = r#"{"timestamp":"2026-08-03T22:00:00.000Z","level":"INFO","target":"gr_session","message":"hi","fields":{"subtitle":"hello"}}"#;
        let line = parse_line(raw.to_owned());
        assert_eq!(line.ts, "2026-08-03T22:00:00.000Z");
        assert_eq!(line.level, "INFO");
        assert_eq!(line.target, "gr_session");
        assert_eq!(line.message, "hi");
        assert_eq!(
            line.fields.get("subtitle").map(String::as_str),
            Some("hello")
        );
    }

    #[test]
    fn parse_line_orders_fields_by_name() {
        let raw = r#"{"timestamp":"t","level":"INFO","target":"t","message":"m","fields":{"zeta":"1","alpha":"2","mid":"3","message":"m"}}"#;
        let names: Vec<String> = parse_line(raw.to_owned()).fields.into_keys().collect();
        assert_eq!(names, ["alpha", "message", "mid", "zeta"]);
    }

    #[test]
    fn parse_line_handles_malformed_input() {
        let line = parse_line("not json".to_owned());
        assert_eq!(line.level, "ERROR");
        assert!(line.message.contains("not json"));
    }

    fn write_tmp(lines: &[&str], trailing_newline: bool) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        let mut body = lines.join("\n");
        if trailing_newline {
            body.push('\n');
        }
        f.write_all(body.as_bytes()).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn read_lines_returns_whole_file_when_shorter_than_tail() {
        let f = write_tmp(&["a", "b", "c"], true);
        let lines = read_lines(f.path(), 10).unwrap();
        assert_eq!(lines, vec!["a", "b", "c"]);
    }

    #[test]
    fn read_lines_takes_only_the_tail() {
        let f = write_tmp(&["a", "b", "c", "d", "e"], true);
        let lines = read_lines(f.path(), 2).unwrap();
        assert_eq!(lines, vec!["d", "e"]);
    }

    #[test]
    fn read_lines_handles_missing_trailing_newline() {
        let f = write_tmp(&["a", "b", "c"], false);
        let lines = read_lines(f.path(), 2).unwrap();
        assert_eq!(lines, vec!["b", "c"]);
    }

    #[test]
    fn read_lines_handles_line_spanning_a_block_boundary() {
        // Block size of 4 bytes forces the backward scan to cross multiple
        // blocks mid-line ("bbbb" is wider than one block).
        let f = write_tmp(&["aa", "bbbb", "cc"], true);
        let lines = read_lines_from(File::open(f.path()).unwrap(), 2, 4).unwrap();
        assert_eq!(lines, vec!["bbbb", "cc"]);
    }

    #[test]
    fn read_lines_truncates_oversized_lines_at_a_char_boundary() {
        // "é" is 2 bytes in UTF-8; placed to straddle the cut point so the
        // truncation must back off to the previous char boundary.
        let mut long_line = "a".repeat(MAX_LINE_BYTES - 1);
        long_line.push('é');
        let f = write_tmp(&[&long_line, "next"], true);
        let lines = read_lines(f.path(), 2).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].len() <= MAX_LINE_BYTES);
        assert!(lines[0].is_char_boundary(lines[0].len()));
        assert_eq!(lines[1], "next");
    }

    #[test]
    fn read_lines_empty_file_returns_empty() {
        let f = tempfile::NamedTempFile::new().unwrap();
        let lines = read_lines(f.path(), 10).unwrap();
        assert!(lines.is_empty());
    }
}
