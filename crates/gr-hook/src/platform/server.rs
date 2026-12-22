//! Creating the host's end of the hook pipe.
//!
//! While the previous instance is closing, Windows can report either the first-instance
//! conflict or the one-instance limit. Retry briefly without relaxing either restriction.

use std::time::Duration;

use gr_core::SessionError;
use tokio::net::windows::named_pipe::NamedPipeServer;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY};

use super::pipe_security;

const CREATE_ATTEMPTS: usize = 10;
const CREATE_RETRY_DELAY: Duration = Duration::from_millis(100);

fn name_in_use(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
    )
}

/// Create the pipe server for `pipe`, open to the account `client_sid`, waiting out a previous
/// instance's teardown.
pub async fn create(pipe: &str, client_sid: &str) -> Result<NamedPipeServer, SessionError> {
    let mut last = None;
    for attempt in 0..CREATE_ATTEMPTS {
        match pipe_security::create_pipe(pipe, client_sid) {
            Ok(server) => return Ok(server),
            Err(e) if name_in_use(&e) => {
                if attempt == 0 {
                    tracing::debug!(pipe, "hook pipe name still in use; retrying");
                }
                last = Some(e);
                tokio::time::sleep(CREATE_RETRY_DELAY).await;
            }
            Err(e) => {
                return Err(SessionError::Provider(format!(
                    "create hook pipe `{pipe}`: {e}"
                )))
            }
        }
    }

    let detail = last.map_or_else(String::new, |e| format!(": {e}"));
    Err(SessionError::Provider(format!(
        "create hook pipe `{pipe}`{detail} — a previous session's pipe may still be closing, \
         or another GameReader instance already has a hook session on this game"
    )))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tokio::net::windows::named_pipe::ClientOptions;

    use crate::platform::token;

    fn own_sid() -> String {
        token::user_sid(std::process::id()).expect("own SID")
    }

    fn unique_pipe(tag: &str) -> String {
        format!(r"\\.\pipe\gr_hook_test_{}_{tag}", std::process::id())
    }

    #[test]
    fn both_windows_name_conflicts_are_retryable() {
        use std::io::Error;

        assert!(super::name_in_use(&Error::from_raw_os_error(5)));
        assert!(super::name_in_use(&Error::from_raw_os_error(231)));
        assert!(!super::name_in_use(&Error::from_raw_os_error(87)));
        assert!(!super::name_in_use(&Error::other("no Windows code")));
    }

    #[tokio::test]
    async fn creates_a_free_pipe_name() {
        let name = unique_pipe("free");
        assert!(super::create(&name, &own_sid()).await.is_ok());
    }

    /// `run` waits on `connect()` twice: a short reattach probe, then a long post-injection
    /// wait. That only works because `connect` is cancel-safe — a client arriving after the
    /// probe timed out must still be picked up by the second wait.
    #[tokio::test]
    async fn a_timed_out_probe_does_not_lose_a_later_client() {
        let name = unique_pipe("two_stage");
        let server = super::create(&name, &own_sid())
            .await
            .expect("create server");

        let probe = tokio::time::timeout(Duration::from_millis(200), server.connect()).await;
        assert!(probe.is_err(), "nothing should have connected yet");

        let client = ClientOptions::new().open(&name).expect("open client");
        tokio::time::timeout(Duration::from_secs(2), server.connect())
            .await
            .expect("second wait sees the client")
            .expect("accept");
        drop(client);
    }

    #[tokio::test]
    async fn a_taken_name_fails_within_the_retry_budget() {
        let name = unique_pipe("taken");
        let _held =
            super::pipe_security::create_pipe(&name, &own_sid()).expect("hold the pipe name");

        let started = Instant::now();
        let error = super::create(&name, &own_sid())
            .await
            .expect_err("name is taken");
        // Bounded, not a hang: the retry ladder is ~1s.
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(error.to_string().contains("another GameReader instance"));
    }
}
