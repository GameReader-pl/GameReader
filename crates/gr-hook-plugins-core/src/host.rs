//! Ergonomic wrapper over the raw `abi_stable` [`HostServices`] handle so plugin authors
//! work with plain `&str` / `Option` / `Result` / `Vec` instead of the `R*` FFI types.

use gr_hook_abi::abi_stable::std_types::RStr;
use gr_hook_abi::{HookError, HostServicesBox, LogLevel};

/// A plugin's handle to the runtime's services. `Send + Sync`, so a plugin may stash it in
/// a `static` (e.g. behind a `OnceCell`) when its detour callbacks — which are bare `fn`
/// pointers without access to the plugin instance — need to call back into the host.
pub struct PluginHost {
    inner: HostServicesBox,
}

impl PluginHost {
    pub fn new(inner: HostServicesBox) -> Self {
        Self { inner }
    }

    /// Install an inline detour; returns the trampoline address used to call the original.
    pub fn install_detour(&self, target: usize, detour: usize) -> Result<usize, HookError> {
        self.inner.install_detour(target, detour).into_result()
    }

    /// Base address of a loaded module by file name (empty name = main executable).
    pub fn module_base(&self, module: &str) -> Option<usize> {
        self.inner.module_base(RStr::from(module)).into_option()
    }

    /// Scan `module_base`'s image for an AOB pattern (e.g. `48 8B 05 ?? ?? ?? ??`).
    pub fn scan_aob(&self, module_base: usize, pattern: &str) -> Option<usize> {
        self.inner
            .scan_aob(module_base, RStr::from(pattern))
            .into_option()
    }

    /// Every match of `pattern` in `module_base`'s image, in ascending address order.
    pub fn scan_aob_all(&self, module_base: usize, pattern: &str) -> Vec<usize> {
        self.inner
            .scan_aob_all(module_base, RStr::from(pattern))
            .into_vec()
    }

    /// Read `len` bytes from the target's memory at `addr`.
    pub fn read_bytes(&self, addr: usize, len: usize) -> Result<Vec<u8>, HookError> {
        self.inner
            .read_bytes(addr, len)
            .into_result()
            .map(|bytes| bytes.into_vec())
    }

    /// Emit a detected subtitle back to the host.
    pub fn emit_subtitle(&self, text: &str, confidence: f32) {
        self.inner.emit_subtitle(RStr::from(text), confidence);
    }

    /// Forward a diagnostic line to the host at `level`.
    pub fn log(&self, level: LogLevel, message: &str) {
        self.inner.log(level, RStr::from(message));
    }

    /// Convenience: log at info level.
    pub fn info(&self, message: &str) {
        self.log(LogLevel::Info, message);
    }

    /// Convenience: log at warn level.
    pub fn warn(&self, message: &str) {
        self.log(LogLevel::Warn, message);
    }
}

#[cfg(test)]
mod tests {
    use gr_hook_abi::LogLevel;

    use crate::test_support::mock_host;

    #[test]
    fn forwards_every_service_to_the_host() {
        let (host, state) = mock_host();
        state
            .modules
            .lock()
            .unwrap()
            .insert("game.exe".into(), 0x4000);
        *state.aob_matches.lock().unwrap() = vec![0x10, 0x20];
        *state.trampoline.lock().unwrap() = Some(0x99);
        state.map(0x1000, vec![1, 2, 3, 4]);

        assert_eq!(host.module_base("game.exe"), Some(0x4000));
        assert_eq!(host.module_base("other.dll"), None);
        assert_eq!(host.scan_aob(0x4000, "48 8B"), Some(0x10));
        assert_eq!(host.scan_aob_all(0x4000, "48 8B"), vec![0x10, 0x20]);
        assert_eq!(host.read_bytes(0x1001, 2).unwrap(), vec![2, 3]);
        assert!(host.read_bytes(0x2000, 1).is_err());
        assert_eq!(host.install_detour(1, 2).unwrap(), 0x99);
        assert_eq!(*state.detours.lock().unwrap(), vec![(1, 2)]);

        host.emit_subtitle("hello", 0.5);
        assert_eq!(
            *state.emitted.lock().unwrap(),
            vec![("hello".to_owned(), 0.5)]
        );

        host.log(LogLevel::Error, "e");
        host.info("i");
        host.warn("w");
        assert!(state.logged(LogLevel::Error, "e"));
        assert!(state.logged(LogLevel::Info, "i"));
        assert!(state.logged(LogLevel::Warn, "w"));
    }

    #[test]
    fn detour_failure_is_an_error() {
        let (host, _state) = mock_host();
        assert!(host.install_detour(1, 2).is_err());
    }
}
