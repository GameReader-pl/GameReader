use std::sync::Arc;
use std::time::Duration;

use gr_core::{SessionError, SubtitleProvider};
use gr_hook::{HookConfig, HookSubtitleProvider};
use tokio::task::JoinHandle;

use crate::console_sink::ConsoleSink;

pub(crate) struct RunningHook {
    provider: Arc<HookSubtitleProvider>,
    pub(crate) task: JoinHandle<Result<(), SessionError>>,
}

impl RunningHook {
    pub(crate) fn start(config: HookConfig) -> Self {
        let provider = Arc::new(HookSubtitleProvider::new(config));
        let running = provider.clone();
        let task = tokio::spawn(async move { running.run(Arc::new(ConsoleSink)).await });
        Self { provider, task }
    }

    pub(crate) async fn stop(&mut self) {
        self.provider.stop().await;
        if tokio::time::timeout(Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            // Production stop is observed in the pipe pump. During connection/injection
            // the task may still be waiting, so also bound shutdown in that phase.
            self.task.abort();
            let _ = (&mut self.task).await;
        }
        eprintln!("Disconnected. The runtime and first plugin remain in the game.");
    }
}
