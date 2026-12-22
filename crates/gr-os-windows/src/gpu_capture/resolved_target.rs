//! Geometry is valid for one capture attempt. Revalidate after a backend
//! failure, and never cache a window position or display size across ticks.

use windows::Win32::Foundation::RECT;

use super::geometry::{
    rect_height, rect_width, resolve_monitor, window_is_minimized, window_rect, MonitorGeometry,
};
use super::{EngineError, SessionKey};

#[derive(Debug, Clone, Copy)]
pub(crate) enum ResolvedTarget {
    Monitor {
        id: Option<u32>,
        monitor: MonitorGeometry,
    },
    Window {
        hwnd: u64,
        rect: RECT,
    },
}

impl ResolvedTarget {
    pub(crate) fn resolve(key: SessionKey) -> Result<Self, EngineError> {
        match key {
            SessionKey::Monitor { id } => resolve_monitor(id)
                .map(|monitor| Self::Monitor { id, monitor })
                .map_err(|message| EngineError::TargetGone { message }),
            // Iconic windows report placeholder dimensions and have no usable pixels.
            SessionKey::Window { hwnd } if window_is_minimized(hwnd) => {
                Err(EngineError::TargetGone {
                    message: "the window is minimized — restore it to capture".to_owned(),
                })
            }
            SessionKey::Window { hwnd } => window_rect(hwnd)
                .map(|rect| Self::Window { hwnd, rect })
                .map_err(|_| EngineError::TargetGone {
                    message: "capture window is no longer available".to_owned(),
                }),
        }
    }

    pub(super) fn key(self) -> SessionKey {
        match self {
            Self::Monitor { id, .. } => SessionKey::Monitor { id },
            Self::Window { hwnd, .. } => SessionKey::Window { hwnd },
        }
    }

    pub(crate) fn dims(self) -> (u32, u32) {
        match self {
            Self::Monitor { monitor, .. } => (monitor.width, monitor.height),
            Self::Window { rect, .. } => (rect_width(rect), rect_height(rect)),
        }
    }
}
