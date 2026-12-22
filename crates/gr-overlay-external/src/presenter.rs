use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};

use gr_core::{OverlayError, OverlayScene, PixelRect};

use crate::commands::{CommandEnvelope, OverlayCommand};
use crate::roi_edit::RoiEditCommitted;
use crate::window::Waker;

/// An asynchronous failure discovered on the overlay thread.
///
/// `generation` is the renderer lifecycle that failed. The orchestrator
/// compares it with its current generation so a late failure from a retired
/// frame or a previous session cannot replace the current state.
#[derive(Debug)]
pub struct OverlayRenderFailure {
    /// Renderer lifecycle generation that produced the failure.
    pub generation: u64,
    /// The render/context failure.
    pub error: OverlayError,
}

/// Callback for failures discovered asynchronously inside the overlay thread
/// (render/swap/context errors). Startup failures are returned synchronously
/// through the command acknowledgement.
///
/// The callback runs on the overlay thread and must return immediately. It
/// must never call back into the presenter: presenter methods block until the
/// same thread acknowledges them, so doing so would deadlock the renderer.
pub type OverlayFailureSink = Arc<dyn Fn(OverlayRenderFailure) + Send + Sync>;

/// A renderer generation that reported an asynchronous failure.
///
/// The string is retained so a command arriving before the failure relay has
/// applied the status still reports the original diagnostic instead of a
/// generic "renderer failed" rejection.
#[derive(Debug, Clone)]
pub(crate) struct FailedRenderer {
    pub(crate) generation: u64,
    pub(crate) reason: String,
}

/// Upper bound for one synchronous overlay command. The overlay thread must
/// acknowledge the command or drop its reply channel; blocking forever here
/// would turn a dead event loop into a hung shortcut/session command.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// Backend-agnostic overlay presenter backed by an egui window running on a
/// dedicated `std::thread`. Scene updates flow through a `crossbeam_channel`
/// so callers (the Tauri-bound overlay orchestrator) stay async-only.
///
/// The thread lives for the app's lifetime and stays parked on its event loop
/// when idle. The *window* follows the port's lifecycle: created by
/// [`prepare`](gr_core::OverlayPresenter::prepare), destroyed together with its
/// GL context by [`close`](gr_core::OverlayPresenter::close), so a later
/// session can prepare it again.
#[derive(Debug)]
pub struct EguiOverlayPresenter {
    pub(crate) cmd_tx: Sender<CommandEnvelope>,
    pub(crate) waker: Waker,
    /// Current lifecycle generation, mirrored into every command envelope.
    /// The orchestrator advances it on session boundaries and after a
    /// renderer failure, which invalidates commands and failures that belong
    /// to the retired lifecycle.
    pub(crate) generation: Arc<AtomicU64>,
    /// Generation of the renderer that reported an asynchronous failure.
    /// Presenter commands that could show or capture input are rejected until
    /// the orchestrator starts a new generation, so a failure reported before
    /// a command acknowledgement cannot then be hidden by a stale success.
    pub(crate) failed_renderer: Arc<Mutex<Option<FailedRenderer>>>,
    pub(crate) command_timeout: Duration,
}

impl EguiOverlayPresenter {
    /// Spawns the dedicated overlay thread. No window or GL context exists
    /// until the first `prepare`/`show`. Returns the presenter alongside the
    /// receiving end of the ROI-edit channel — a plain `crossbeam_channel`
    /// receiver rather than a `gr_core::OverlayPresenter` method, since
    /// `gr-core` stays free of I/O/channel dependencies; the caller (`gr-tauri`)
    /// already depends on this crate concretely to construct the presenter,
    /// so holding the concrete receiver alongside it is no extra coupling.
    #[must_use]
    pub fn new() -> (Self, Receiver<RoiEditCommitted>) {
        Self::new_with_xwayland(false)
    }

    /// Spawns the overlay thread with an explicit XWayland choice.
    ///
    /// `force_x11` is used on a Wayland session where the overlay runs on
    /// XWayland: winit otherwise selects its Wayland backend because
    /// `WAYLAND_DISPLAY` is present, and a Wayland toplevel cannot provide the
    /// overlay's placement, stacking, or click-through contract. On native X11
    /// the default backend is already X11; on Windows/macOS this flag is
    /// ignored.
    #[must_use]
    pub fn new_with_xwayland(force_x11: bool) -> (Self, Receiver<RoiEditCommitted>) {
        Self::new_with_failure_sink(force_x11, Arc::new(|_failure| {}))
    }

    /// Spawns the overlay thread and forwards asynchronous render failures to
    /// `failure_sink`. The composition root uses this to route the failure
    /// through the overlay controller so its visibility/tracker state and the
    /// retained frontend status stay in sync.
    #[must_use]
    pub fn new_with_failure_sink(
        force_x11: bool,
        failure_sink: OverlayFailureSink,
    ) -> (Self, Receiver<RoiEditCommitted>) {
        Self::new_with_failure_sink_and_timeout(force_x11, failure_sink, COMMAND_TIMEOUT)
    }

    fn new_with_failure_sink_and_timeout(
        force_x11: bool,
        failure_sink: OverlayFailureSink,
        command_timeout: Duration,
    ) -> (Self, Receiver<RoiEditCommitted>) {
        let (cmd_tx, cmd_rx) = unbounded::<CommandEnvelope>();
        let (edit_tx, edit_rx) = unbounded::<RoiEditCommitted>();
        let waker: Waker = Arc::new(OnceLock::new());
        let thread_waker = Arc::clone(&waker);
        let generation = Arc::new(AtomicU64::new(0));
        let thread_generation = Arc::clone(&generation);
        let failed_renderer = Arc::new(Mutex::new(None));
        let thread_failed_renderer = Arc::clone(&failed_renderer);
        std::thread::Builder::new()
            .name("egui-overlay".to_owned())
            .spawn(move || {
                crate::window::run_event_loop(
                    cmd_rx,
                    thread_waker,
                    edit_tx,
                    failure_sink,
                    force_x11,
                    thread_generation,
                    thread_failed_renderer,
                );
            })
            .expect("failed to spawn egui-overlay thread");
        (
            Self {
                cmd_tx,
                waker,
                generation,
                failed_renderer,
                command_timeout,
            },
            edit_rx,
        )
    }

    fn send(&self, command: OverlayCommand) -> Result<(), OverlayError> {
        let generation = self.generation.load(Ordering::Acquire);

        // A renderer that already failed must not be reused for an operation
        // that could hide the failure behind a late successful
        // acknowledgement. Hide/Close are cleanup and always allowed.
        if !command.is_fail_safe() {
            let failed = self
                .failed_renderer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(failed) = failed.filter(|failed| failed.generation == generation) {
                return Err(OverlayError::Presenter(format!(
                    "{} (the overlay renderer needs a new lifecycle generation before it can be \
                     shown again)",
                    failed.reason
                )));
            }
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let (reply, reply_rx) = crossbeam_channel::bounded(1);
        self.cmd_tx
            .send(CommandEnvelope {
                command,
                reply,
                generation,
                deadline: Instant::now() + self.command_timeout,
                cancelled: Arc::clone(&cancelled),
            })
            .map_err(|error| {
                OverlayError::Presenter(format!("overlay event loop is not running: {error}"))
            })?;
        // Wake the parked event loop. Before the proxy is published the loop
        // has not started yet and drains the queue on its own first pass.
        if let Some(proxy) = self.waker.get() {
            if let Err(error) = proxy.send_event(()) {
                tracing::warn!(%error, "failed to wake the overlay event loop");
            }
        }
        match reply_rx.recv_timeout(self.command_timeout) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(reason)) => Err(OverlayError::Presenter(reason)),
            Err(RecvTimeoutError::Timeout) => {
                // The renderer may still be executing (or about to execute)
                // this envelope. Mark it cancelled so the command processor
                // refuses to show/capture input after any slow setup.
                cancelled.store(true, Ordering::Release);
                Err(OverlayError::Presenter(
                    "the overlay thread did not acknowledge the command in time".to_owned(),
                ))
            }
            Err(RecvTimeoutError::Disconnected) => Err(OverlayError::Presenter(
                "the overlay thread stopped before applying the command".to_owned(),
            )),
        }
    }
}

impl gr_core::OverlayPresenter for EguiOverlayPresenter {
    fn prepare(&self) -> Result<(), OverlayError> {
        self.send(OverlayCommand::Prepare)
    }

    fn show(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError> {
        self.update(placement, scene)
    }

    fn update(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError> {
        self.send(OverlayCommand::Update {
            placement,
            scene: scene.clone(),
        })
    }

    fn hide(&self) -> Result<(), OverlayError> {
        self.send(OverlayCommand::Hide)
    }

    fn close(&self) -> Result<(), OverlayError> {
        self.send(OverlayCommand::Close)
    }

    fn set_roi_edit_mode(&self, enabled: bool) -> Result<(), OverlayError> {
        self.send(OverlayCommand::SetInteractive(enabled))
    }

    fn set_lifecycle_generation(&self, generation: u64) -> Result<(), OverlayError> {
        self.generation.store(generation, Ordering::Release);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::OverlayPresenter;

    fn presenter_with_fake_loop(
        handler: impl Fn(OverlayCommand) -> Option<Result<(), String>> + Send + 'static,
    ) -> EguiOverlayPresenter {
        let (cmd_tx, cmd_rx) = unbounded::<CommandEnvelope>();
        std::thread::spawn(move || {
            while let Ok(envelope) = cmd_rx.recv() {
                let Some(result) = handler(envelope.command) else {
                    // Drop the reply channel: the caller sees Disconnected,
                    // exactly like an event loop that died mid-command.
                    return;
                };
                if envelope.reply.send(result).is_err() {
                    return;
                }
            }
        });
        EguiOverlayPresenter {
            cmd_tx,
            waker: Arc::new(OnceLock::new()),
            generation: Arc::new(AtomicU64::new(0)),
            failed_renderer: Arc::new(Mutex::new(None)),
            command_timeout: COMMAND_TIMEOUT,
        }
    }

    fn scene() -> OverlayScene {
        OverlayScene {
            branding: None,
            rois: Vec::new(),
            target_width: 10,
            target_height: 10,
            volume: None,
        }
    }

    #[test]
    fn update_ack_reports_successful_renderer_application() {
        let presenter = presenter_with_fake_loop(|_| Some(Ok(())));
        presenter
            .update(
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
                &scene(),
            )
            .expect("acknowledged update");
    }

    #[test]
    fn update_ack_exposes_renderer_creation_failure() {
        let presenter =
            presenter_with_fake_loop(|_| Some(Err("failed to create GL context".to_owned())));
        let error = presenter
            .update(
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
                &scene(),
            )
            .unwrap_err();
        assert!(matches!(
            error,
            OverlayError::Presenter(reason) if reason.contains("GL context")
        ));
    }

    #[test]
    fn a_dead_overlay_thread_is_a_presenter_error_not_a_silent_enqueue() {
        let presenter = presenter_with_fake_loop(|command| {
            if matches!(command, OverlayCommand::Prepare) {
                None
            } else {
                Some(Ok(()))
            }
        });
        // The fake loop exits without replying on `Prepare`, which is the
        // same acknowledgement failure a dead overlay event loop produces.
        let result = presenter.prepare();
        assert!(matches!(result, Err(OverlayError::Presenter(_))));
    }

    #[test]
    fn a_failed_generation_rejects_show_but_still_allows_cleanup() {
        let presenter = presenter_with_fake_loop(|_| Some(Ok(())));
        *presenter.failed_renderer.lock().expect("failed renderer") = Some(FailedRenderer {
            generation: 0,
            reason: "the overlay frame could not be presented: swap failed".to_owned(),
        });

        let error = presenter
            .prepare()
            .expect_err("failed renderer is not reusable");
        assert!(matches!(
            error,
            OverlayError::Presenter(reason)
                if reason.contains("swap failed") && reason.contains("new lifecycle generation")
        ));
        presenter.hide().expect("hide is cleanup");
        presenter.close().expect("close is cleanup");

        presenter
            .set_lifecycle_generation(1)
            .expect("new generation");
        presenter.prepare().expect("a new generation may rebuild");
    }
}
