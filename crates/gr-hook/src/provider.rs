//! The [`gr_core::SubtitleProvider`] the session drives.

use std::sync::Arc;

use async_trait::async_trait;
use gr_core::{DetectionSink, SessionError, SubtitleProvider};
use tokio::sync::watch;

use crate::config::HookConfig;

/// Game-hook subtitle provider. Constructed by the composition root with a [`HookConfig`]
/// describing where the hook resources live and which game to target.
#[derive(Debug, Clone)]
pub struct HookSubtitleProvider {
    config: HookConfig,
    /// Fired by [`SubtitleProvider::stop`] so `run` returns and closes the pipe instead of
    /// being aborted mid-read. The in-game runtime treats that close as "session over" and
    /// starts listening for the next one, so a prompt, deterministic close is what lets the
    /// next session reattach in half a second.
    shutdown: watch::Sender<bool>,
}

impl HookSubtitleProvider {
    pub fn new(config: HookConfig) -> Self {
        Self {
            config,
            shutdown: watch::channel(false).0,
        }
    }
}

#[async_trait]
impl SubtitleProvider for HookSubtitleProvider {
    async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        #[cfg(windows)]
        {
            crate::platform::run(&self.config, sink, self.shutdown.subscribe()).await
        }
        #[cfg(not(windows))]
        {
            // Keep the configured target/resources alive in the stub so the
            // constructor contract is identical on every target.
            let _ = (&self.config, sink);
            Err(SessionError::Provider(
                "hook subtitle provider is only available on Windows".to_owned(),
            ))
        }
    }

    async fn stop(&self) {
        // A closed receiver just means `run` already returned.
        let _ = self.shutdown.send(true);
    }
}
