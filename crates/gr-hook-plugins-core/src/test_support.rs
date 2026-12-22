//! In-memory [`HostServices`] double shared by the crate's unit tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gr_hook_abi::abi_stable::sabi_trait::TD_Opaque;
use gr_hook_abi::abi_stable::std_types::{ROption, RResult, RStr, RVec};
use gr_hook_abi::{HookError, HostServices, HostServices_TO, LogLevel};

use crate::PluginHost;

/// Everything the mock host serves and records, shared with the test that built it.
#[derive(Default)]
pub(crate) struct MockState {
    /// `(base address, bytes)` regions served by `read_bytes`.
    pub regions: Mutex<Vec<(usize, Vec<u8>)>>,
    pub modules: Mutex<HashMap<String, usize>>,
    pub aob_matches: Mutex<Vec<usize>>,
    /// Trampoline returned by `install_detour`; `None` makes installs fail.
    pub trampoline: Mutex<Option<usize>>,
    pub detours: Mutex<Vec<(usize, usize)>>,
    pub emitted: Mutex<Vec<(String, f32)>>,
    pub logs: Mutex<Vec<(LogLevel, String)>>,
}

impl MockState {
    pub(crate) fn map(&self, base: usize, bytes: Vec<u8>) {
        self.regions.lock().unwrap().push((base, bytes));
    }

    pub(crate) fn logged(&self, level: LogLevel, needle: &str) -> bool {
        let logs = self.logs.lock().unwrap();
        logs.iter().any(|(l, m)| *l == level && m.contains(needle))
    }
}

struct MockHost(Arc<MockState>);

impl HostServices for MockHost {
    fn install_detour(&self, target: usize, detour: usize) -> RResult<usize, HookError> {
        self.0.detours.lock().unwrap().push((target, detour));
        match *self.0.trampoline.lock().unwrap() {
            Some(trampoline) => RResult::ROk(trampoline),
            None => RResult::RErr(HookError::install("mock detour refused")),
        }
    }

    fn module_base(&self, module: RStr<'_>) -> ROption<usize> {
        let modules = self.0.modules.lock().unwrap();
        modules.get(module.as_str()).copied().into()
    }

    fn scan_aob(&self, _module_base: usize, _pattern: RStr<'_>) -> ROption<usize> {
        self.0.aob_matches.lock().unwrap().first().copied().into()
    }

    fn scan_aob_all(&self, _module_base: usize, _pattern: RStr<'_>) -> RVec<usize> {
        self.0.aob_matches.lock().unwrap().clone().into()
    }

    fn read_bytes(&self, addr: usize, len: usize) -> RResult<RVec<u8>, HookError> {
        let regions = self.0.regions.lock().unwrap();
        for (base, bytes) in regions.iter() {
            let end = addr.checked_add(len);
            if addr >= *base && end.is_some_and(|end| end <= base + bytes.len()) {
                let start = addr - base;
                return RResult::ROk(bytes[start..start + len].to_vec().into());
            }
        }
        RResult::RErr(HookError::memory("mock address unmapped"))
    }

    fn emit_subtitle(&self, text: RStr<'_>, confidence: f32) {
        let text = text.as_str().to_owned();
        self.0.emitted.lock().unwrap().push((text, confidence));
    }

    fn log(&self, level: LogLevel, message: RStr<'_>) {
        let message = message.as_str().to_owned();
        self.0.logs.lock().unwrap().push((level, message));
    }
}

/// A [`PluginHost`] over a fresh mock, plus the state handle for arranging and asserting.
pub(crate) fn mock_host() -> (PluginHost, Arc<MockState>) {
    let state = Arc::new(MockState::default());
    let boxed = HostServices_TO::from_value(MockHost(state.clone()), TD_Opaque);
    (PluginHost::new(boxed), state)
}
