//! Pumps newline-delimited [`HookMessage`]s off the named pipe (host = server) and turns
//! subtitles into [`DetectedSubtitle`]s on the session sink. Runs until the runtime
//! disconnects (game closed) or the session asks the provider to stop.

use std::sync::Arc;

use gr_core::{DetectedSubtitle, DetectionSink};
use gr_hook_ipc::{HookMessage, LogLevel};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::watch;

/// Read loop over a connected pipe server.
///
/// Returning drops `server`, which closes the pipe — the signal the in-game runtime waits for
/// before it goes back to listening for the next session. That makes a cooperative stop the
/// difference between reattaching in half a second and reattaching whenever the aborted task
/// happens to be collected.
pub async fn pump(
    server: NamedPipeServer,
    sink: Arc<dyn DetectionSink>,
    mut shutdown: watch::Receiver<bool>,
) {
    // A receiver created after the sender already fired never sees `changed()`, so a stop
    // that raced ahead of `run` has to be caught here or the pump would never return.
    if *shutdown.borrow_and_update() {
        return;
    }

    let mut reader = BufReader::new(server);
    let mut line = String::new();
    loop {
        line.clear();
        tokio::select! {
            _ = shutdown.changed() => {
                tracing::debug!("hook pump stopping at the session's request");
                break;
            }
            // `read_line` is not cancel-safe, but the only cancellation here breaks out of
            // the loop for good, so a discarded partial line is exactly what we want.
            read = reader.read_line(&mut line) => match read {
                Ok(0) => {
                    tracing::info!("hook pipe closed by runtime");
                    break;
                }
                Ok(_) => handle_line(line.trim_end_matches(['\r', '\n']), &sink),
                Err(e) => {
                    tracing::warn!(error = %e, "hook pipe read error");
                    break;
                }
            },
        }
    }
}

fn handle_line(line: &str, sink: &Arc<dyn DetectionSink>) {
    if line.is_empty() {
        return;
    }
    match HookMessage::decode_line(line) {
        Ok(HookMessage::Subtitle {
            text, confidence, ..
        }) => sink.emit(DetectedSubtitle::new(text, confidence)),
        Ok(HookMessage::Ready) => tracing::info!("hook runtime ready"),
        Ok(HookMessage::Log { level, message }) => log_from_runtime(level, &message),
        Ok(HookMessage::Error { message }) => {
            tracing::warn!(message, "hook runtime reported error")
        }
        Ok(_) => tracing::debug!(line, "ignoring unknown hook message variant"),
        Err(e) => tracing::debug!(error = %e, line, "undecodable hook message"),
    }
}

fn log_from_runtime(level: LogLevel, message: &str) {
    match level {
        LogLevel::Trace => tracing::trace!(target: "gr_hook::runtime", "{message}"),
        LogLevel::Debug => tracing::debug!(target: "gr_hook::runtime", "{message}"),
        LogLevel::Info => tracing::info!(target: "gr_hook::runtime", "{message}"),
        LogLevel::Warn => tracing::warn!(target: "gr_hook::runtime", "{message}"),
        LogLevel::Error => tracing::error!(target: "gr_hook::runtime", "{message}"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use gr_core::{DetectedSubtitle, DetectionSink};
    use gr_hook_ipc::HookMessage;
    use tokio::io::AsyncWriteExt;
    use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
    use tokio::sync::watch;

    use super::pump;

    #[derive(Default)]
    struct RecordingSink {
        seen: Mutex<Vec<String>>,
    }

    impl DetectionSink for RecordingSink {
        fn emit(&self, detection: DetectedSubtitle) {
            self.seen.lock().expect("sink mutex").push(detection.text);
        }
    }

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn unique_pipe() -> String {
        format!(
            r"\\.\pipe\gr_hook_pump_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )
    }

    /// Server + connected client on a fresh pipe name, in the same order `run` uses: create
    /// the server, let the client in, then accept.
    async fn connected() -> (
        tokio::net::windows::named_pipe::NamedPipeServer,
        tokio::net::windows::named_pipe::NamedPipeClient,
    ) {
        let name = unique_pipe();
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .expect("create server");
        let client = ClientOptions::new().open(&name).expect("open client");
        server.connect().await.expect("accept client");
        (server, client)
    }

    #[tokio::test]
    async fn subtitles_reach_the_sink_and_the_shutdown_signal_ends_the_pump() {
        let (server, mut client) = connected().await;
        let sink = Arc::new(RecordingSink::default());
        let (tx, rx) = watch::channel(false);

        let line = HookMessage::Subtitle {
            text: "Well, well, well.".to_owned(),
            confidence: 1.0,
            game: None,
            timestamp_ms: None,
        }
        .encode_line()
        .expect("encode");
        client.write_all(line.as_bytes()).await.expect("write");

        let pumping = tokio::spawn(pump(server, sink.clone(), rx));
        // Let the line land before asking the pump to stop.
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(true).expect("signal shutdown");

        tokio::time::timeout(Duration::from_secs(2), pumping)
            .await
            .expect("pump returns on shutdown")
            .expect("pump task");
        assert_eq!(
            sink.seen.lock().expect("sink mutex").as_slice(),
            ["Well, well, well.".to_owned()]
        );
    }

    #[tokio::test]
    async fn a_disconnecting_runtime_ends_the_pump() {
        let (server, client) = connected().await;
        let (_tx, rx) = watch::channel(false);
        drop(client);

        tokio::time::timeout(
            Duration::from_secs(2),
            pump(server, Arc::new(RecordingSink::default()), rx),
        )
        .await
        .expect("pump returns on EOF");
    }

    #[tokio::test]
    async fn a_shutdown_that_races_ahead_of_the_pump_still_stops_it() {
        let (server, _client) = connected().await;
        let (tx, rx) = watch::channel(false);
        tx.send(true).expect("signal shutdown");

        tokio::time::timeout(
            Duration::from_secs(2),
            pump(server, Arc::new(RecordingSink::default()), rx),
        )
        .await
        .expect("pump returns immediately");
    }
}
