//! Manual smoke test for the egui overlay window.
//!
//! Shows the overlay over a fixed screen rectangle for a few seconds so the
//! things that cannot be unit-tested — transparency, click-through, absence of
//! a taskbar button, and that anything is painted at all — can be eyeballed or
//! screenshotted.
//!
//! Run with: `cargo run -p gr-overlay-external --example overlay_smoke [secs]`

use std::time::Duration;

use gr_core::{CenterLineBand, OverlayPresenter, OverlayRoi, OverlayScene, PixelRect};
use gr_overlay_external::EguiOverlayPresenter;

fn main() {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .init();

    // `GR_OVERLAY_SMOKE_RECT=x,y,w,h` overrides the placement. A full-monitor
    // rect is the interesting case: a borderless topmost window that exactly
    // covers the screen can be promoted out of DWM composition, which is not
    // reproducible at the default windowed size.
    let placement = std::env::var("GR_OVERLAY_SMOKE_RECT")
        .ok()
        .and_then(|raw| {
            let parts: Vec<i32> = raw
                .split(',')
                .filter_map(|p| p.trim().parse().ok())
                .collect();
            match parts[..] {
                [x, y, w, h] => Some(PixelRect {
                    x,
                    y,
                    width: w.max(1) as u32,
                    height: h.max(1) as u32,
                }),
                _ => None,
            }
        })
        .unwrap_or(PixelRect {
            x: 200,
            y: 150,
            width: 1000,
            height: 700,
        });
    let scene = OverlayScene {
        branding: Some("GameReader 2.0".to_owned()),
        rois: vec![
            OverlayRoi {
                name: "Napisy".to_owned(),
                rect: PixelRect {
                    x: 120,
                    y: 480,
                    width: 760,
                    height: 140,
                },
                // Two bands — a wide centred one and an off-centre one — so the
                // smoke test shows both the fill tint and the dashed edges, and
                // makes an off-by-one in the ratio projection visible.
                bands: vec![
                    CenterLineBand::centered(0.5),
                    CenterLineBand {
                        start_ratio: 0.05,
                        width_ratio: 0.1,
                        enabled: true,
                    },
                ],
            },
            OverlayRoi {
                name: "HUD".to_owned(),
                rect: PixelRect {
                    x: 60,
                    y: 80,
                    width: 300,
                    height: 90,
                },
                // Left bare: an ROI with no filter must render exactly as it did
                // before center-line guides existed.
                bands: Vec::new(),
            },
        ],
        target_width: placement.width,
        target_height: placement.height,
        volume: Some(150),
    };

    let hold = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse::<u64>().ok())
        .unwrap_or(10);

    // Each cycle destroys and rebuilds the window, which is what a session
    // stop/start does — and the path where the scene used to come up blank
    // because the rebuilt painter never received egui's font atlas.
    let cycles = std::env::args()
        .nth(2)
        .and_then(|arg| arg.parse::<u32>().ok())
        .unwrap_or(1);

    // Force the XWayland path for the manual smoke test on a Wayland session:
    // `GR_OVERLAY_FORCE_X11=1` mirrors `overlay_requires_xwayland()` in the
    // production composition root. Without it, an X11-only environment still
    // selects X11 because no Wayland socket is present.
    let force_x11 = std::env::var_os("GR_OVERLAY_FORCE_X11").is_some();
    let (presenter, _roi_edits) = EguiOverlayPresenter::new_with_xwayland(force_x11);
    for cycle in 1..=cycles {
        presenter.prepare().expect("prepare");
        presenter.show(placement, &scene).expect("show");
        tracing::info!(cycle, hold, ?placement, "overlay shown");
        std::thread::sleep(Duration::from_secs(hold));

        presenter.close().expect("close");
        tracing::info!(cycle, "overlay closed");
        std::thread::sleep(Duration::from_secs(1));
    }
}
