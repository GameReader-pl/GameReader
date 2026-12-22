//! Linux-only production-path regression for repeated overlay window teardown.
//!
//! Winit's X11 `DestroyNotify` handler destroys the XIM input context with
//! `expect("Failed to destroy input context")`. If `glXDestroyWindow` runs
//! after the underlying X11 window, its pending `GLXBadWindow` error is
//! reported by that handler and panics the dedicated `egui-overlay` thread.
//! The presenter then reports a disconnected channel on the next command —
//! the retained "overlay presenter error" notice the board reported.
//!
//! This test drives the real presenter through several prepare → show → close
//! cycles. It is opt-in because it needs an X11 display and creates a window on
//! the developer's desktop:
//!
//! ```sh
//! GR_OVERLAY_LIFECYCLE_TEST=1 \
//!   cargo test -p gr-overlay-external --test overlay_lifecycle -- --test-threads=1
//! ```
//!
//! CI runs it under `xvfb-run`.

#![cfg(target_os = "linux")]

use std::time::Duration;

use gr_core::{OverlayPresenter, OverlayScene, PixelRect};
use gr_overlay_external::EguiOverlayPresenter;

const CYCLES: u64 = 3;

fn scene() -> OverlayScene {
    OverlayScene {
        branding: Some("GameReader lifecycle test".to_owned()),
        rois: Vec::new(),
        target_width: 320,
        target_height: 200,
        volume: None,
    }
}

#[test]
fn repeated_prepare_show_close_keeps_the_overlay_thread_alive() {
    if std::env::var_os("GR_OVERLAY_LIFECYCLE_TEST").is_none() {
        eprintln!(
            "skipping overlay lifecycle test; set GR_OVERLAY_LIFECYCLE_TEST=1 and provide DISPLAY"
        );
        return;
    }
    assert!(
        std::env::var_os("DISPLAY").is_some(),
        "GR_OVERLAY_LIFECYCLE_TEST needs an X11 DISPLAY (native X11 or XWayland)"
    );

    let (presenter, _roi_edits) = EguiOverlayPresenter::new_with_xwayland(true);
    let placement = PixelRect {
        x: 40,
        y: 40,
        width: 320,
        height: 200,
    };

    for cycle in 1..=CYCLES {
        presenter
            .set_lifecycle_generation(cycle)
            .unwrap_or_else(|error| panic!("cycle {cycle}: set generation failed: {error}"));
        presenter
            .prepare()
            .unwrap_or_else(|error| panic!("cycle {cycle}: prepare failed: {error}"));
        presenter
            .show(placement, &scene())
            .unwrap_or_else(|error| panic!("cycle {cycle}: show failed: {error}"));
        // Let the event loop paint and process the X11 ConfigureNotify.
        std::thread::sleep(Duration::from_millis(250));
        presenter
            .close()
            .unwrap_or_else(|error| panic!("cycle {cycle}: close failed: {error}"));
        // Give winit's asynchronous `DestroyNotify` a chance to run. With the
        // bug this is where `GLXBadWindow` panics the overlay thread.
        std::thread::sleep(Duration::from_millis(300));
    }

    // A dead event loop would accept the next command on its disconnected
    // channel and fail here; the production error string is "overlay event
    // loop is not running".
    presenter
        .set_lifecycle_generation(CYCLES + 1)
        .expect("set generation after repeated teardown");
    presenter
        .prepare()
        .expect("the overlay event loop must survive repeated teardown");
    presenter.close().expect("final close");
}
