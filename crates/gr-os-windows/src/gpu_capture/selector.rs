use std::env;
use std::fmt;

use arrayvec::ArrayVec;
use windows::core::HSTRING;
use windows::Foundation::Metadata::ApiInformation;
use windows::Graphics::Capture::{
    GraphicsCaptureAccess, GraphicsCaptureAccessKind, GraphicsCaptureSession,
};
use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Wgc,
    Dxgi,
    Gdi,
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Wgc => "wgc",
            Self::Dxgi => "dxgi",
            Self::Gdi => "gdi",
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Caps {
    pub(crate) wgc: bool,
    pub(crate) borderless: bool,
    pub(crate) cursor_toggle: bool,
    pub(crate) min_update_interval: bool,
    pub(crate) dxgi: bool,
    pub(crate) forced: Option<Tier>,
}

impl Caps {
    pub(crate) fn probe() -> Self {
        let session_type = HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession");
        let access_type = HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureAccess");
        let supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
        let borderless =
            ApiInformation::IsPropertyPresent(&session_type, &HSTRING::from("IsBorderRequired"))
                .unwrap_or(false)
                && ApiInformation::IsTypePresent(&access_type).unwrap_or(false)
                && request_borderless_access();
        let cursor_toggle = ApiInformation::IsPropertyPresent(
            &session_type,
            &HSTRING::from("IsCursorCaptureEnabled"),
        )
        .unwrap_or(false);
        let min_update_interval =
            ApiInformation::IsPropertyPresent(&session_type, &HSTRING::from("MinUpdateInterval"))
                .unwrap_or(false);
        let forced = env::var("GR_CAPTURE_TIER").ok().and_then(|value| {
            match value.trim().to_ascii_lowercase().as_str() {
                "wgc" => Some(Tier::Wgc),
                "dxgi" => Some(Tier::Dxgi),
                "gdi" => Some(Tier::Gdi),
                _ => None,
            }
        });

        Self {
            wgc: supported && borderless,
            borderless,
            cursor_toggle,
            min_update_interval,
            dxgi: true,
            forced,
        }
    }

    #[cfg(test)]
    pub(super) fn synthetic(wgc: bool, dxgi: bool, forced: Option<Tier>) -> Self {
        Self {
            wgc,
            borderless: wgc,
            cursor_toggle: wgc,
            min_update_interval: wgc,
            dxgi,
            forced,
        }
    }
}

fn request_borderless_access() -> bool {
    GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
        .and_then(|operation| operation.join())
        .is_ok_and(|status| status == AppCapabilityAccessStatus::Allowed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    Fatal,
    Transient,
}

#[derive(Debug, Clone)]
pub(crate) struct TierLadder {
    tiers: ArrayVec<Tier, 3>,
    active_index: usize,
    transient_failures: u8,
}

impl TierLadder {
    pub(crate) fn new(caps: Caps) -> Self {
        let candidates: &[Tier] = match caps.forced {
            Some(Tier::Wgc) | None => &[Tier::Wgc, Tier::Dxgi, Tier::Gdi],
            Some(Tier::Dxgi) => &[Tier::Dxgi, Tier::Gdi],
            Some(Tier::Gdi) => &[Tier::Gdi],
        };
        let mut tiers: ArrayVec<Tier, 3> = ArrayVec::new();
        for &tier in candidates {
            let enabled = match tier {
                Tier::Wgc => caps.wgc,
                Tier::Dxgi => caps.dxgi,
                Tier::Gdi => true,
            };
            if enabled {
                tiers.push(tier);
            }
        }
        if tiers.is_empty() {
            tiers.push(Tier::Gdi);
        }
        Self {
            tiers,
            active_index: 0,
            transient_failures: 0,
        }
    }

    pub(crate) fn active(&self) -> Tier {
        self.tiers[self.active_index]
    }

    pub(crate) fn record_success(&mut self) {
        self.transient_failures = 0;
    }

    pub(crate) fn record_failure(&mut self, kind: FailureKind) -> bool {
        if self.active() == Tier::Gdi {
            return false;
        }
        match kind {
            FailureKind::Fatal => self.demote(),
            FailureKind::Transient => {
                self.transient_failures = self.transient_failures.saturating_add(1);
                if self.transient_failures >= 3 {
                    self.demote()
                } else {
                    false
                }
            }
        }
    }

    fn demote(&mut self) -> bool {
        if self.active_index + 1 >= self.tiers.len() {
            return false;
        }
        self.active_index += 1;
        self.transient_failures = 0;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win11_ladder_starts_with_wgc() {
        let ladder = TierLadder::new(Caps::synthetic(true, true, None));
        assert_eq!(ladder.active(), Tier::Wgc);
    }

    #[test]
    fn win10_ladder_starts_with_dxgi() {
        let ladder = TierLadder::new(Caps::synthetic(false, true, None));
        assert_eq!(ladder.active(), Tier::Dxgi);
    }

    #[test]
    fn fatal_failure_demotes_immediately() {
        let mut ladder = TierLadder::new(Caps::synthetic(true, true, None));
        assert!(ladder.record_failure(FailureKind::Fatal));
        assert_eq!(ladder.active(), Tier::Dxgi);
    }

    #[test]
    fn three_transient_failures_demote() {
        let mut ladder = TierLadder::new(Caps::synthetic(true, true, None));
        assert!(!ladder.record_failure(FailureKind::Transient));
        assert!(!ladder.record_failure(FailureKind::Transient));
        assert!(ladder.record_failure(FailureKind::Transient));
        assert_eq!(ladder.active(), Tier::Dxgi);
    }

    #[test]
    fn success_resets_transient_count() {
        let mut ladder = TierLadder::new(Caps::synthetic(true, true, None));
        assert!(!ladder.record_failure(FailureKind::Transient));
        assert!(!ladder.record_failure(FailureKind::Transient));
        ladder.record_success();
        assert!(!ladder.record_failure(FailureKind::Transient));
        assert_eq!(ladder.active(), Tier::Wgc);
    }

    #[test]
    fn gdi_is_terminal() {
        let mut ladder = TierLadder::new(Caps::synthetic(false, false, None));
        assert_eq!(ladder.active(), Tier::Gdi);
        assert!(!ladder.record_failure(FailureKind::Fatal));
        assert_eq!(ladder.active(), Tier::Gdi);
    }

    #[test]
    fn forced_gdi_skips_gpu_tiers() {
        let ladder = TierLadder::new(Caps::synthetic(true, true, Some(Tier::Gdi)));
        assert_eq!(ladder.active(), Tier::Gdi);
    }
}
