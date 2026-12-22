use abi_stable::std_types::RString;
use abi_stable::StableAbi;

/// FFI-safe error crossing the runtime↔plugin boundary. Mirrors the kinds of failure a
/// plugin's `install` or a host service call can hit. Carried by value (no `dyn Error`)
/// so it stays `StableAbi`.
#[repr(C)]
#[derive(StableAbi, Debug, Clone, PartialEq, Eq)]
pub enum HookError {
    /// A required module / pattern / function could not be located in the game.
    NotFound(RString),
    /// Installing a detour failed.
    Install(RString),
    /// Reading or scanning process memory failed.
    Memory(RString),
    /// Catch-all with a human-readable message.
    Other(RString),
}

impl HookError {
    /// Convenience constructor for [`HookError::NotFound`] from anything string-like.
    pub fn not_found(msg: impl Into<RString>) -> Self {
        HookError::NotFound(msg.into())
    }

    /// Convenience constructor for [`HookError::Install`].
    pub fn install(msg: impl Into<RString>) -> Self {
        HookError::Install(msg.into())
    }

    /// Convenience constructor for [`HookError::Memory`].
    pub fn memory(msg: impl Into<RString>) -> Self {
        HookError::Memory(msg.into())
    }

    /// Convenience constructor for [`HookError::Other`].
    pub fn other(msg: impl Into<RString>) -> Self {
        HookError::Other(msg.into())
    }
}

impl core::fmt::Display for HookError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            HookError::NotFound(m) => write!(f, "not found: {m}"),
            HookError::Install(m) => write!(f, "detour install failed: {m}"),
            HookError::Memory(m) => write!(f, "memory error: {m}"),
            HookError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for HookError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_build_the_matching_variant() {
        assert_eq!(
            HookError::not_found("pattern"),
            HookError::NotFound("pattern".into())
        );
        assert_eq!(
            HookError::install("detour"),
            HookError::Install("detour".into())
        );
        assert_eq!(HookError::memory("scan"), HookError::Memory("scan".into()));
        assert_eq!(HookError::other("misc"), HookError::Other("misc".into()));
    }

    #[test]
    fn display_prefixes_each_variant_distinctly() {
        assert_eq!(
            HookError::not_found("pattern").to_string(),
            "not found: pattern"
        );
        assert_eq!(
            HookError::install("detour").to_string(),
            "detour install failed: detour"
        );
        assert_eq!(HookError::memory("scan").to_string(), "memory error: scan");
        assert_eq!(HookError::other("misc").to_string(), "misc");
    }

    #[test]
    fn implements_std_error() {
        let err: Box<dyn std::error::Error> = Box::new(HookError::other("boxed"));
        assert_eq!(err.to_string(), "boxed");
    }
}
