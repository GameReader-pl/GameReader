//! Composition root for the OCR subtitle provider. The provider owns the
//! capture handle, the OCR engine, the settings write-through, and the
//! `ProviderStatus` broadcast; the rest of `gr-tauri` consumes it through
//! Tauri-managed state.

use std::sync::Arc;

use gr_core::OcrSettings;
use gr_ocr::{
    OcrProviderDeps, OcrSubtitleProvider, ProviderStatus, ScreenCapture, SharedDetector,
    SharedRecognizer,
};

use parking_lot::Mutex as PlMutex;
use tauri::AppHandle;
use tokio::sync::{broadcast, RwLock};

/// Tauri-managed state handle. The provider lives for the lifetime of the app;
/// the session-start command wraps it in `OcrSubtitleProviderAdapter` for
/// `gr-session` consumption.
pub type SharedOcr = Arc<OcrSubtitleProvider>;

/// Everything the app manages for OCR: the provider plus the two shared model
/// singletons (also handed to the dev-preview commands so a model loads at most
/// once) and the status broadcast.
pub struct OcrHandles {
    pub provider: SharedOcr,
    pub detector: SharedDetector,
    pub recognizer: SharedRecognizer,
    pub status_tx: broadcast::Sender<ProviderStatus>,
}

/// Build the OCR provider at app-startup. The detector + recognizer slots start
/// empty (`None`) — the real MNN models are loaded lazily on first use into the
/// same shared slots the provider and dev preview share, so
/// `OcrSubtitleProvider::run` fails-soft with `ProviderError { message: "OCR
/// engine not loaded …" }` until the models under `<resource_dir>/ocr-models/`
/// have been loaded.
pub fn build(initial_ocr: OcrSettings) -> Result<OcrHandles, String> {
    let capture: Arc<dyn ScreenCapture> = build_capture()?;
    let detector: SharedDetector = Arc::new(PlMutex::new(None));
    let recognizer: SharedRecognizer = Arc::new(PlMutex::new(None));
    let settings = Arc::new(RwLock::new(initial_ocr));
    let (status_tx, _status_rx) = broadcast::channel(16);

    let provider = OcrSubtitleProvider::new(OcrProviderDeps {
        capture,
        detector: Arc::clone(&detector),
        recognizer: Arc::clone(&recognizer),
        settings,
        status_tx: status_tx.clone(),
    });

    Ok(OcrHandles {
        provider: Arc::new(provider),
        detector,
        recognizer,
        status_tx,
    })
}

fn build_capture() -> Result<Arc<dyn ScreenCapture>, String> {
    gr_os::screen_capture()
}

/// Forward `ProviderStatus` into Tauri events. Mounted once at startup; the
/// receiver lives for the app's lifetime so it never falls behind the slow
/// ones. `Ready`/`Loading` are pure logging; `Error { message }` becomes a
/// frontend-visible `provider-error` event.
pub fn spawn_status_forwarder(app: AppHandle, mut rx: broadcast::Receiver<ProviderStatus>) {
    use tauri_specta::Event;

    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ProviderStatus::Loading) => tracing::info!(source = "ocr-status", "loading"),
                Ok(ProviderStatus::Ready) => tracing::info!(source = "ocr-status", "ready"),
                Ok(ProviderStatus::Error { message }) => {
                    tracing::warn!(source = "ocr-status", error = %message, "error");
                    let _ = crate::session_events::ProviderError { message }.emit(&app);
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::debug!(source = "ocr-status", skipped = n, "status receiver lagged");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}
