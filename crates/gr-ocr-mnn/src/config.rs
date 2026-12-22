//! Runtime configuration. The enum discriminants are MNN's own values so the
//! FFI layer can cast straight across without a translation table.

/// Compute backend. Only [`Backend::Cpu`] is compiled in — `build.rs` switches
/// every GPU backend off, because the GPU belongs to the game we are reading
/// subtitles out of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Backend {
    /// `MNN_FORWARD_CPU`.
    #[default]
    Cpu = 0,
}

/// Arithmetic precision. [`Precision::Low`] is fp16 on capable CPUs and is the
/// main accuracy-for-speed lever.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Precision {
    /// `Precision_Normal` — MNN picks per op.
    #[default]
    Normal = 0,
    /// `Precision_High` — fp32 throughout.
    High = 1,
    /// `Precision_Low` — fp16 where the backend supports it.
    Low = 2,
}

/// How aggressively MNN trades memory for speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum MemoryMode {
    /// `Memory_Normal`.
    #[default]
    Normal = 0,
    /// `Memory_High` — more scratch, fewer recomputations.
    High = 1,
    /// `Memory_Low` — smaller arenas.
    Low = 2,
}

/// Scheduling hint passed through to the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum PowerMode {
    /// `Power_Normal`.
    #[default]
    Normal = 0,
    /// `Power_High` — prefer big cores.
    High = 1,
    /// `Power_Low` — prefer efficiency cores.
    Low = 2,
}

/// Everything needed to stand up a [`crate::Runtime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeConfig {
    /// Compute backend.
    pub backend: Backend,
    /// Worker threads MNN may use. Clamped to at least 1 when applied.
    pub num_thread: u32,
    /// Arithmetic precision.
    pub precision: Precision,
    /// Memory/speed trade-off.
    pub memory: MemoryMode,
    /// Scheduling hint.
    pub power: PowerMode,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            backend: Backend::Cpu,
            num_thread: 4,
            precision: Precision::Normal,
            memory: MemoryMode::Normal,
            power: PowerMode::Normal,
        }
    }
}

impl RuntimeConfig {
    /// Sets the worker thread count.
    #[must_use]
    pub fn with_threads(mut self, threads: u32) -> Self {
        self.num_thread = threads;
        self
    }

    /// Sets the arithmetic precision.
    #[must_use]
    pub fn with_precision(mut self, precision: Precision) -> Self {
        self.precision = precision;
        self
    }

    /// Sets the memory/speed trade-off.
    #[must_use]
    pub fn with_memory(mut self, memory: MemoryMode) -> Self {
        self.memory = memory;
        self
    }

    /// Sets the scheduling hint.
    #[must_use]
    pub fn with_power(mut self, power: PowerMode) -> Self {
        self.power = power;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_cpu_fp32_four_threads() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.backend, Backend::Cpu);
        assert_eq!(cfg.num_thread, 4);
        assert_eq!(cfg.precision, Precision::Normal);
    }

    #[test]
    fn builders_chain() {
        let cfg = RuntimeConfig::default()
            .with_threads(8)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low)
            .with_power(PowerMode::High);
        assert_eq!(cfg.num_thread, 8);
        assert_eq!(cfg.precision, Precision::Low);
        assert_eq!(cfg.memory, MemoryMode::Low);
        assert_eq!(cfg.power, PowerMode::High);
    }

    #[test]
    fn discriminants_match_mnn_enum_values() {
        assert_eq!(Precision::Low as i32, 2);
        assert_eq!(MemoryMode::Low as i32, 2);
        assert_eq!(PowerMode::High as i32, 1);
        assert_eq!(Backend::Cpu as i32, 0);
    }
}
