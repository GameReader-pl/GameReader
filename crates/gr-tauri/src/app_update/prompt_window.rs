use gr_core::{PromptWindow, UpdateError, UpdateErrorKind};
use tauri::{AppHandle, Manager};

use crate::main_window::MAIN_LABEL;

/// The main window as the owner of Microsoft Store prompts.
pub(super) struct MainPromptWindow {
    app: AppHandle,
}

impl MainPromptWindow {
    pub(super) fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl PromptWindow for MainPromptWindow {
    fn run_with_handle(&self, task: Box<dyn FnOnce(isize) + Send>) -> Result<(), UpdateError> {
        let failed = |detail: String| UpdateError::new(UpdateErrorKind::Other, detail);
        let window = self
            .app
            .get_webview_window(MAIN_LABEL)
            .ok_or_else(|| failed("the main window is closed".to_owned()))?;
        let handle = window.hwnd().map_err(|e| failed(e.to_string()))?.0 as isize;
        self.app
            .run_on_main_thread(move || task(handle))
            .map_err(|e| failed(e.to_string()))
    }
}
