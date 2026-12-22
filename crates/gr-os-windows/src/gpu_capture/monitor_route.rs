use gr_core::PixelRect;

use super::geometry::{window_geometry, MonitorGeometry, WindowGeometry};
use super::{CaptureRequest, ResolvedTarget, RoiBatch};

#[derive(Debug)]
pub(super) struct MonitorRoute<'a> {
    pub(super) monitor: MonitorGeometry,
    pub(super) rois: RoiBatch<'a>,
    pub(super) full_monitor: bool,
}

impl<'a> MonitorRoute<'a> {
    pub(super) fn new(target: ResolvedTarget, request: CaptureRequest<'a>) -> Result<Self, String> {
        match target {
            ResolvedTarget::Monitor { monitor, .. } => {
                let rois = match request {
                    CaptureRequest::Rois(rois) => RoiBatch::Borrowed(rois),
                    CaptureRequest::Full => RoiBatch::one(PixelRect {
                        x: 0,
                        y: 0,
                        width: monitor.width,
                        height: monitor.height,
                    }),
                };
                Ok(Self {
                    monitor,
                    rois,
                    full_monitor: matches!(request, CaptureRequest::Full),
                })
            }
            ResolvedTarget::Window { hwnd, rect } => {
                Ok(Self::window(window_geometry(hwnd, rect)?, request))
            }
        }
    }

    fn window(window: WindowGeometry, request: CaptureRequest<'a>) -> Self {
        let rois = match request {
            CaptureRequest::Rois(rois) => {
                RoiBatch::map(rois, |roi| window.projection.pixel_rect(roi))
            }
            CaptureRequest::Full => RoiBatch::one(window.projection.full_rect()),
        };
        Self {
            monitor: window.monitor,
            rois,
            full_monitor: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_capture::geometry::WindowOnMonitor;

    const RECT: PixelRect = PixelRect {
        x: 10,
        y: 20,
        width: 100,
        height: 50,
    };

    #[test]
    fn monitor_reuses_resolved_size_and_borrows_projected_rois() {
        let monitor = MonitorGeometry::for_test(-800, 0, 800, 600);
        let target = ResolvedTarget::Monitor {
            id: Some(23),
            monitor,
        };
        let rois = [RECT; 7];
        let route = MonitorRoute::new(target, CaptureRequest::Rois(&rois)).unwrap();
        assert_eq!(route.monitor, monitor);
        assert!(std::ptr::eq(route.rois.as_slice(), rois.as_slice()));
        let full = MonitorRoute::new(target, CaptureRequest::Full).unwrap();
        assert!(full.full_monitor);
        assert_eq!(
            full.rois.as_slice(),
            &[PixelRect {
                x: 0,
                y: 0,
                width: 800,
                height: 600
            }]
        );
    }

    #[test]
    fn window_batches_clip_to_the_monitor_even_when_they_spill() {
        let window = WindowGeometry {
            monitor: MonitorGeometry::for_test(0, 0, 800, 600),
            projection: WindowOnMonitor::new(750, 540, 200, 200, 0, 0, 800, 600),
        };
        for len in [1, 8] {
            let rois = vec![RECT; len];
            let route = MonitorRoute::window(window, CaptureRequest::Rois(&rois));
            assert!(!route.full_monitor);
            assert_eq!(
                route.rois.as_slice(),
                vec![
                    PixelRect {
                        x: 760,
                        y: 560,
                        width: 40,
                        height: 40
                    };
                    len
                ]
            );
        }
    }
}
