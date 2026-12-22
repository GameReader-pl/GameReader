use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

use super::{monitor_geometry, MonitorGeometry};

/// Keep only the selected display. With no id, the first usable monitor
/// remains the fallback if the primary display cannot be queried.
struct MonitorSearch {
    id: Option<u32>,
    selected: Option<MonitorGeometry>,
}

impl MonitorSearch {
    fn visit(&mut self, handle: usize, query: impl FnOnce() -> Option<MonitorGeometry>) {
        if self.id.is_some_and(|id| id != handle as u32)
            || self
                .selected
                .is_some_and(|m| self.id.is_some() || m.is_primary)
        {
            return;
        }
        if let Some(monitor) = query() {
            if self.selected.is_none() || monitor.is_primary {
                self.selected = Some(monitor);
            }
        }
    }
}

pub(crate) fn resolve_monitor(id: Option<u32>) -> Result<MonitorGeometry, String> {
    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        // SAFETY: EnumDisplayMonitors synchronously passes our live search state.
        let search = unsafe { &mut *(data.0 as *mut MonitorSearch) };
        search.visit(monitor.0 as usize, || monitor_geometry(monitor).ok());
        BOOL(1)
    }

    let mut search = MonitorSearch { id, selected: None };
    // SAFETY: the callback borrows the stack-local search only during this call.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM((&mut search as *mut MonitorSearch) as isize),
        )
    };
    if !ok.as_bool() {
        return Err("EnumDisplayMonitors failed".to_owned());
    }
    search.selected.ok_or_else(|| match id {
        Some(id) => format!("monitor {id} is no longer available"),
        None => "no display monitor is available".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_supersedes_first_usable_fallback_and_ends_queries() {
        let mut search = MonitorSearch {
            id: None,
            selected: None,
        };
        let mut first = MonitorGeometry::for_test(-800, 0, 800, 600);
        first.is_primary = false;
        search.visit(1, || None);
        search.visit(2, || Some(first));
        search.visit(3, || Some(MonitorGeometry { left: 800, ..first }));
        assert_eq!(search.selected, Some(first));
        let primary = MonitorGeometry::for_test(0, 0, 1920, 1080);
        search.visit(4, || Some(primary));
        search.visit(5, || panic!("primary already resolved"));
        assert_eq!(search.selected, Some(primary));
    }

    #[test]
    fn named_display_queries_only_the_requested_handle() {
        let mut search = MonitorSearch {
            id: Some(12),
            selected: None,
        };
        search.visit(1, || panic!("wrong display"));
        assert!(search.selected.is_none());
        let target = MonitorGeometry::for_test(0, 0, 1024, 768);
        search.visit(12, || Some(target));
        search.visit(12, || panic!("already resolved"));
        assert_eq!(search.selected, Some(target));
    }
}
