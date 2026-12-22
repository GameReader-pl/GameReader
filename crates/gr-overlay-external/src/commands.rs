use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::Sender;
use gr_core::OverlayScene;
use gr_core::PixelRect;

/// One command plus the acknowledgement the caller blocks on and the
/// lifecycle metadata the renderer thread uses to decide whether the command
/// is still allowed to have side effects.
///
/// The presenter cannot treat a successful channel send as proof that the
/// renderer exists: the event loop may fail to build the winit/GL window, or
/// may have exited. The overlay thread therefore acknowledges every command
/// after applying it, and a failed/dropped acknowledgement becomes a real
/// [`gr_core::OverlayError::Presenter`] instead of a silent no-op.
pub(crate) struct CommandEnvelope {
    pub(crate) command: OverlayCommand,
    pub(crate) reply: Sender<Result<(), String>>,
    /// Renderer lifecycle that issued the command. A command from an older
    /// generation must never show, hide, destroy, or capture input for a
    /// newer session/window.
    pub(crate) generation: u64,
    /// Absolute deadline after which the presenting caller has already
    /// returned a timeout. The renderer thread re-checks this after any slow
    /// setup, so a late command cannot show a window the caller was told
    /// failed.
    pub(crate) deadline: Instant,
    /// Set by the presenter when it gives up waiting for the acknowledgement.
    /// Unlike the deadline this also invalidates a command whose setup is
    /// already in progress.
    pub(crate) cancelled: Arc<AtomicBool>,
}

/// Commands pushed from session-overlay callers to the egui thread. The
/// egui thread owns all rendered state — callers never touch it.
///
/// The variants mirror [`gr_core::OverlayPresenter`] one-for-one so the port's
/// window lifecycle (`prepare` creates, `close` destroys) is expressed inside
/// the event loop rather than by starting and stopping the thread.
pub(crate) enum OverlayCommand {
    /// Create the window + GL resources up front (still hidden) so the
    /// session's first `Update` doesn't pay creation latency.
    Prepare,
    /// Place, resize, and re-render the window with the given scene. Creates
    /// the window first if `Prepare` was skipped. The scene's `volume` field
    /// carries the transient OSD value.
    Update {
        placement: PixelRect,
        scene: OverlayScene,
    },
    /// Hide the window without destroying it; the window is kept resident so
    /// the next `Update` is cheap.
    Hide,
    /// Destroy the window, GL context, and painter. The thread stays parked on
    /// its event loop so a later `Prepare`/`Update` can build them again.
    Close,
    /// Toggle interactive ROI-edit mode. `true` disables click-through and
    /// draws drag handles on every ROI in the retained scene; `false`
    /// restores normal click-through display. See
    /// [`gr_core::OverlayPresenter::set_roi_edit_mode`].
    SetInteractive(bool),
}

impl OverlayCommand {
    /// True for commands whose only possible effect is to reduce on-screen
    /// exposure. These stay valid after their deadline because skipping them
    /// would leave a stale window visible; they can never show or enable
    /// input.
    pub(crate) fn is_fail_safe(&self) -> bool {
        matches!(self, Self::Hide | Self::Close)
    }

    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Update { .. } => "update",
            Self::Hide => "hide",
            Self::Close => "close",
            Self::SetInteractive(_) => "set interactive",
        }
    }
}
