//! xdg-desktop-portal ScreenCast session ownership.
//!
//! One authorized source is kept per process. Selection is an explicit user
//! action: the command opens the system picker, keeps the granted PipeWire
//! stream alive, and returns an opaque [`CaptureTarget::Portal`] handle. A
//! session start, preview and ROI capture all read the same stream, so the
//! user is never asked twice for the same source. Selecting again closes the
//! previous session first. An idle selection is released by
//! [`close_portal_target`]; a session consumes the exact handle and later
//! releases it through [`release_portal_target`] after its provider stops.

mod stream;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
use ashpd::desktop::{PersistMode, Session};
use gr_core::{CaptureTarget, PixelRect};
use parking_lot::Mutex;
use tokio::sync::Mutex as AsyncMutex;
use tracing::{info, warn};
use uuid::Uuid;

use crate::frame::FrameStore;
use stream::PortalStream;
pub(crate) use stream::FIRST_FRAME_TIMEOUT;

/// The live, authorized portal source. Only one may exist at a time because
/// the picker is opened with `multiple=false` and the target handle is opaque.
struct ActivePortal {
    id: String,
    session: Session<Screencast>,
    stream: PortalStream,
    frames: Arc<FrameStore>,
    /// Compositor-coordinate rectangle reported by the ScreenCast portal, if
    /// it reported enough information to place the external overlay. The
    /// portal documents `position` as monitor-only; a window/virtual selection
    /// stays `None` and the overlay reports that reason instead of guessing.
    /// Mapping into X11 pixels happens in `overlay_geometry`, on every
    /// geometry query, so a changed monitor layout cannot leave a stale Start
    /// rectangle in use.
    overlay_rect: Option<PixelRect>,
    /// Source kind reported by the portal, kept so a missing rectangle can be
    /// explained precisely.
    source_type: Option<SourceType>,
}

/// D-Bus close is best-effort and bounded; a stuck portal must not hold the
/// selection command or app shutdown open.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

async fn close_session(session: &Session<Screencast>) -> Result<(), String> {
    match tokio::time::timeout(CLOSE_TIMEOUT, session.close()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => {
            warn!(%error, "failed to close the portal ScreenCast session");
            Err(format!(
                "failed to close the portal ScreenCast session: {error}"
            ))
        }
        Err(_) => {
            warn!("timed out closing the portal ScreenCast session");
            Err("timed out closing the portal ScreenCast session".to_owned())
        }
    }
}

impl ActivePortal {
    /// Releases the PipeWire consumer first, then closes the D-Bus session so
    /// the compositor can tear the source down without waiting for us.
    ///
    /// The registry entry is already removed before this runs; an error here is
    /// a compositor cleanup failure, not a handle that can be reused.
    async fn close(self) -> Result<(), String> {
        let Self {
            session,
            mut stream,
            ..
        } = self;
        stream.stop();
        close_session(&session).await
    }
}

static ACTIVE: OnceLock<Mutex<Option<ActivePortal>>> = OnceLock::new();
static SELECT_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();

fn active() -> &'static Mutex<Option<ActivePortal>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

/// Opens the system source picker and keeps the granted stream.
///
/// The returned target is opaque: pass it to `start_session` (or the geometry
/// command) unchanged. Cancellation is returned as an error and leaves no
/// session behind.
pub async fn select() -> Result<CaptureTarget, String> {
    let select_lock = SELECT_LOCK.get_or_init(|| AsyncMutex::new(()));
    let _guard = select_lock.lock().await;

    // Replacing a selection is explicit and ordered: close the old portal
    // session before the compositor shows the new picker. Take the guard out
    // of the `if let` so it is released before the await (parking_lot guards
    // are not Send).
    let previous = { active().lock().take() };
    if let Some(previous) = previous {
        // Best-effort replacement: `close_session` already logs a failure. The
        // old handle is gone from the registry either way.
        let _ = previous.close().await;
    }

    let proxy = Screencast::new()
        .await
        .map_err(|error| portal_error("could not open the ScreenCast portal", error))?;
    let session = proxy
        .create_session(Default::default())
        .await
        .map_err(|error| portal_error("could not create a ScreenCast session", error))?;
    if let Err(error) = proxy
        .select_sources(
            &session,
            ashpd::desktop::screencast::SelectSourcesOptions::default()
                .set_cursor_mode(CursorMode::HIDDEN)
                .set_sources(SourceType::MONITOR | SourceType::WINDOW | SourceType::VIRTUAL)
                .set_multiple(false)
                .set_persist_mode(PersistMode::DoNot),
        )
        .await
    {
        let message = portal_error("could not configure the ScreenCast source", error);
        let _ = close_session(&session).await;
        return Err(message);
    }

    // `start` waits for the user's response; `response()` then carries the
    // selected streams. A cancelled dialog is an ordinary error.
    let started = match proxy.start(&session, None, Default::default()).await {
        Ok(started) => started,
        Err(error) => {
            let message = portal_error("screen-cast source selection was cancelled", error);
            let _ = close_session(&session).await;
            return Err(message);
        }
    };
    let streams = match started.response() {
        Ok(streams) => streams,
        Err(error) => {
            let message = portal_error("screen-cast source selection failed", error);
            let _ = close_session(&session).await;
            return Err(message);
        }
    };
    let Some(chosen) = streams.streams().first().cloned() else {
        let _ = close_session(&session).await;
        return Err("the screen-cast portal returned no source".to_owned());
    };
    let node_id = chosen.pipe_wire_node_id();
    let fd = match proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await
    {
        Ok(fd) => fd,
        Err(error) => {
            let message = portal_error("could not open the portal PipeWire remote", error);
            let _ = close_session(&session).await;
            return Err(message);
        }
    };

    let frames = FrameStore::new();
    let mut stream = match PortalStream::spawn(node_id, fd, Arc::clone(&frames)) {
        Ok(stream) => stream,
        Err(error) => {
            let _ = close_session(&session).await;
            return Err(error);
        }
    };
    let format = {
        let frames = Arc::clone(&frames);
        match tokio::task::spawn_blocking(move || frames.wait_format(FIRST_FRAME_TIMEOUT))
            .await
            .map_err(|error| format!("portal first-frame wait failed: {error}"))
            .and_then(|result| result)
        {
            Ok(format) => format,
            Err(error) => {
                stream.stop();
                let _ = close_session(&session).await;
                return Err(error);
            }
        }
    };
    let label = label_for(chosen.source_type(), format.width, format.height);
    let overlay_rect =
        overlay_rect_from_stream(chosen.source_type(), chosen.position(), chosen.size());
    if let Some(rect) = overlay_rect {
        info!(
            x = rect.x,
            y = rect.y,
            width = rect.width,
            height = rect.height,
            "portal source reports overlay geometry"
        );
    } else {
        info!(
            source_type = ?chosen.source_type(),
            position = ?chosen.position(),
            size = ?chosen.size(),
            "portal source has no usable overlay geometry"
        );
    }
    let id = Uuid::new_v4().to_string();
    info!(%id, node_id, width = format.width, height = format.height, "portal capture source selected");
    *active().lock() = Some(ActivePortal {
        id: id.clone(),
        session,
        stream,
        frames,
        overlay_rect,
        source_type: chosen.source_type(),
    });
    Ok(CaptureTarget::Portal { id, name: label })
}

/// What taking an exact handle out of the registry found.
enum Selection<T> {
    /// The registry held this exact handle; it is now owned by the caller.
    Taken(T),
    /// A different, newer selection is live and was left untouched.
    Superseded,
    /// No selection is live (already closed).
    Gone,
}

fn take_selection<T>(slot: &mut Option<T>, id: &str, id_of: impl Fn(&T) -> &str) -> Selection<T> {
    match slot.as_ref() {
        Some(current) if id_of(current) == id => match slot.take() {
            Some(current) => Selection::Taken(current),
            None => Selection::Gone,
        },
        Some(_) => Selection::Superseded,
        None => Selection::Gone,
    }
}

/// Closes a selection by its opaque handle. Closing an already-closed selection
/// is a no-op; a different live handle is rejected so a stale frontend cannot
/// tear down the session the user just replaced.
pub async fn close(id: &str) -> Result<(), String> {
    match take_and_close(id).await? {
        Selection::Taken(()) | Selection::Gone => Ok(()),
        Selection::Superseded => Err("the portal source is not the active selection".to_owned()),
    }
}

/// Releases a handle on behalf of the native session lifecycle.
///
/// Returns `Ok(true)` when this call took and closed the exact live selection.
/// A handle that a newer selection already replaced is left alone and reported
/// as `Ok(false)` — that is not a cleanup failure. An `Err` means the registry
/// released the handle but the compositor's D-Bus close failed.
pub async fn release(id: &str) -> Result<bool, String> {
    match take_and_close(id).await? {
        Selection::Taken(()) => Ok(true),
        Selection::Gone | Selection::Superseded => Ok(false),
    }
}

/// Takes the exact live handle out of the registry before awaiting the close,
/// so a concurrent selection or close can never race the D-Bus teardown.
async fn take_and_close(id: &str) -> Result<Selection<()>, String> {
    let selected = {
        let mut slot = active().lock();
        take_selection(&mut slot, id, |selected| selected.id.as_str())
    };
    match selected {
        Selection::Taken(selected) => {
            selected.close().await?;
            info!(%id, "portal capture source closed");
            Ok(Selection::Taken(()))
        }
        Selection::Superseded => Ok(Selection::Superseded),
        Selection::Gone => Ok(Selection::Gone),
    }
}

/// Resolves the opaque target handle to its live frame store.
pub(crate) fn frames_for(id: &str) -> Result<Arc<FrameStore>, String> {
    active()
        .lock()
        .as_ref()
        .filter(|selected| selected.id == id)
        .map(|selected| Arc::clone(&selected.frames))
        .ok_or_else(|| {
            "the portal capture source is no longer selected; choose a source again".to_owned()
        })
}

/// Width and height of the newest frame for a live selection.
pub(crate) fn dimensions(id: &str) -> Result<(u32, u32), String> {
    let frame = frames_for(id)?.latest_frame()?;
    Ok((frame.width, frame.height))
}

/// Compositor-coordinate rectangle of the live portal source.
///
/// The ScreenCast portal documents `position` as meaningful only for monitor
/// streams; a window/virtual source is rejected rather than guessing a
/// placement from whatever coordinates the portal happened to send. The size
/// is the compositor-coordinate size the portal reported, not necessarily the
/// captured frame size (a compositor may scale the stream). This value is
/// **not** an X11 pixel rectangle: `overlay_geometry` maps it against the live
/// RandR layout and refuses a layout it cannot prove.
pub(crate) fn overlay_rect(id: &str) -> Result<PixelRect, String> {
    let active = active().lock();
    let selected = active.as_ref().ok_or_else(|| {
        "the portal capture source is no longer selected; choose a source again".to_owned()
    })?;
    if selected.id != id {
        return Err("the portal capture source was replaced by a newer selection".to_owned());
    }
    match selected.overlay_rect {
        Some(rect) => Ok(rect),
        None if selected
            .source_type
            .is_some_and(|kind| kind.contains(SourceType::WINDOW))
            => Err(
                "the desktop portal does not expose a global position for a selected window; choose a monitor source for the external overlay"
                    .to_owned(),
            ),
        None if selected
            .source_type
            .is_some_and(|kind| kind.contains(SourceType::VIRTUAL))
            => Err(
                "a virtual portal source has no position on the desktop; choose a monitor source for the external overlay"
                    .to_owned(),
            ),
        None => Err(
            "the desktop portal did not report global geometry for this source; the external overlay needs a monitor source on X11"
                .to_owned(),
        ),
    }
}

fn overlay_rect_from_stream(
    source_type: Option<SourceType>,
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
) -> Option<PixelRect> {
    // Monitor-only on purpose: the portal spec says `position` is only
    // meaningful for monitor streams, and a window stream with a placeholder
    // `(0, 0)` would put the overlay in the wrong place.
    if !source_type.is_some_and(|kind| kind.contains(SourceType::MONITOR)) {
        return None;
    }
    let (x, y) = position?;
    let (width, height) = size?;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(PixelRect {
        x,
        y,
        width: u32::try_from(width).unwrap_or(u32::MAX),
        height: u32::try_from(height).unwrap_or(u32::MAX),
    })
}

fn label_for(source_type: Option<SourceType>, width: u32, height: u32) -> String {
    let kind = match source_type {
        Some(types) if types.contains(SourceType::WINDOW) => "Okno",
        Some(types) if types.contains(SourceType::VIRTUAL) => "Źródło wirtualne",
        _ => "Monitor",
    };
    format!("{kind} {width}×{height}")
}

fn portal_error(context: &str, error: ashpd::Error) -> String {
    match error {
        ashpd::Error::PortalNotFound(_) => {
            "the system screen-cast portal is not available; install xdg-desktop-portal for your desktop"
                .to_owned()
        }
        other => format!("{context}: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_stream_geometry_is_reported_in_compositor_space() {
        assert_eq!(
            overlay_rect_from_stream(
                Some(SourceType::MONITOR),
                Some((-1920, 40)),
                Some((1920, 1080)),
            ),
            Some(PixelRect {
                x: -1920,
                y: 40,
                width: 1920,
                height: 1080,
            })
        );
    }

    #[test]
    fn window_and_virtual_streams_never_guess_a_position() {
        assert_eq!(
            overlay_rect_from_stream(Some(SourceType::WINDOW), Some((100, 100)), Some((800, 600)),),
            None
        );
        assert_eq!(
            overlay_rect_from_stream(Some(SourceType::VIRTUAL), Some((0, 0)), Some((1280, 720)),),
            None
        );
        assert_eq!(
            overlay_rect_from_stream(None, Some((0, 0)), Some((1280, 720))),
            None
        );
    }

    #[test]
    fn incomplete_or_empty_monitor_geometry_is_rejected() {
        assert_eq!(
            overlay_rect_from_stream(Some(SourceType::MONITOR), None, Some((1920, 1080))),
            None
        );
        assert_eq!(
            overlay_rect_from_stream(Some(SourceType::MONITOR), Some((0, 0)), None),
            None
        );
        assert_eq!(
            overlay_rect_from_stream(Some(SourceType::MONITOR), Some((0, 0)), Some((0, 1080)),),
            None
        );
    }

    #[test]
    fn labels_name_the_selected_source_kind_and_size() {
        assert_eq!(
            label_for(Some(SourceType::MONITOR), 1920, 1080),
            "Monitor 1920×1080"
        );
        assert_eq!(
            label_for(Some(SourceType::WINDOW), 800, 600),
            "Okno 800×600"
        );
        assert_eq!(
            label_for(Some(SourceType::VIRTUAL), 1280, 720),
            "Źródło wirtualne 1280×720"
        );
        assert_eq!(label_for(None, 640, 480), "Monitor 640×480");
    }

    #[test]
    fn missing_handles_are_descriptive_and_close_is_idempotent() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("test runtime");
        assert!(frames_for("missing")
            .unwrap_err()
            .contains("no longer selected"));
        runtime.block_on(close("missing")).unwrap();
        assert!(!runtime.block_on(release("missing")).unwrap());
    }

    #[test]
    fn exact_selection_is_taken_and_a_newer_one_is_left_alone() {
        let mut slot = Some("portal-1".to_owned());
        assert!(matches!(
            take_selection(&mut slot, "portal-2", |id| id.as_str()),
            Selection::Superseded
        ));
        assert_eq!(
            slot.as_deref(),
            Some("portal-1"),
            "a stale handle must not remove a newer selection"
        );

        match take_selection(&mut slot, "portal-1", |id| id.as_str()) {
            Selection::Taken(id) => assert_eq!(id, "portal-1"),
            _ => panic!("the exact live handle must be taken"),
        }
        assert!(slot.is_none());
        assert!(matches!(
            take_selection(&mut slot, "portal-1", |id| id.as_str()),
            Selection::Gone
        ));
    }
}
