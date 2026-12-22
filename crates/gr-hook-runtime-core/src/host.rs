//! The runtime's implementation of the [`HostServices`] contract handed to each plugin.
//! It wires the ABI primitives onto the concrete engine pieces (detours, scanner, memory)
//! and the pipe back to the host.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gr_hook_abi::abi_stable::std_types::{ROption, RResult, RStr, RVec};
use gr_hook_abi::{HookError, HostServices, LogLevel as AbiLogLevel};
use gr_hook_ipc::{HookMessage, LogLevel as IpcLogLevel};

use crate::detours::DetourEngine;
use crate::pipe_client::PipeClient;
use crate::{memory, modules, scanner};

/// Concrete [`HostServices`] backed by the runtime's detour engine, scanner, memory reader,
/// and the host pipe. Ownership is moved into the plugin via the root module constructor, so
/// it (and the detours it holds) lives as long as the plugin — i.e. for the game's lifetime,
/// across every host session. The shared [`PipeClient`] is what keeps that working: later
/// sessions re-open that same client in place rather than handing the plugin a new one.
pub struct HostServicesImpl {
    detours: Arc<dyn DetourEngine>,
    pipe: Arc<PipeClient>,
    /// Captured from the *first* `Init` in this process. A later session may carry a
    /// different voice pack's label; that is cosmetic, because the host ignores
    /// `Subtitle.game`.
    label: String,
}

impl HostServicesImpl {
    pub fn new(detours: Arc<dyn DetourEngine>, pipe: Arc<PipeClient>, label: String) -> Self {
        Self {
            detours,
            pipe,
            label,
        }
    }
}

fn now_ms() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

fn map_level(level: AbiLogLevel) -> IpcLogLevel {
    match level {
        AbiLogLevel::Trace => IpcLogLevel::Trace,
        AbiLogLevel::Debug => IpcLogLevel::Debug,
        AbiLogLevel::Info => IpcLogLevel::Info,
        AbiLogLevel::Warn => IpcLogLevel::Warn,
        AbiLogLevel::Error => IpcLogLevel::Error,
    }
}

impl HostServices for HostServicesImpl {
    fn install_detour(&self, target: usize, detour: usize) -> RResult<usize, HookError> {
        match self.detours.install(target, detour) {
            Ok(trampoline) => RResult::ROk(trampoline),
            Err(e) => RResult::RErr(e),
        }
    }

    fn module_base(&self, module: RStr<'_>) -> ROption<usize> {
        match modules::module_base(module.as_str()) {
            Some(base) => ROption::RSome(base),
            None => ROption::RNone,
        }
    }

    fn scan_aob(&self, module_base: usize, pattern: RStr<'_>) -> ROption<usize> {
        match scanner::scan_aob(module_base, pattern.as_str()) {
            Some(addr) => ROption::RSome(addr),
            None => ROption::RNone,
        }
    }

    fn scan_aob_all(&self, module_base: usize, pattern: RStr<'_>) -> RVec<usize> {
        RVec::from(scanner::scan_aob_all(module_base, pattern.as_str()))
    }

    fn read_bytes(&self, addr: usize, len: usize) -> RResult<RVec<u8>, HookError> {
        match memory::read_bytes(addr, len) {
            Ok(bytes) => RResult::ROk(RVec::from(bytes)),
            Err(e) => RResult::RErr(e),
        }
    }

    fn emit_subtitle(&self, text: RStr<'_>, confidence: f32) {
        // Called on the game's own detour threads. Between sessions there is no host to send
        // to and the hooks stay installed, so bail out before allocating or serialising
        // anything — this runs for as long as the game does.
        if !self.pipe.is_connected() {
            return;
        }
        self.pipe.send(&HookMessage::Subtitle {
            text: text.as_str().to_owned(),
            confidence,
            game: Some(self.label.clone()),
            timestamp_ms: now_ms(),
        });
    }

    fn log(&self, level: AbiLogLevel, message: RStr<'_>) {
        self.pipe.send(&HookMessage::Log {
            level: map_level(level),
            message: message.as_str().to_owned(),
        });
    }
}
